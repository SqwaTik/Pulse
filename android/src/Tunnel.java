package io.sqwatik.pulse;

import android.app.*;
import android.content.*;
import android.net.*;
import android.os.*;
import io.nekohasekai.libbox.*;
import io.nekohasekai.libbox.NetworkInterface;
import java.io.IOException;
import java.util.*;
import java.util.concurrent.*;

public final class Tunnel extends VpnService implements PlatformInterface, CommandServerHandler {
  static volatile String status = "Отключено";
  static volatile boolean active;

  /** Name and key of the server in use. */
  static volatile String actual = "", actualKey = "";

  static final String SELECT = "io.sqwatik.pulse.SELECT";
  private final Map<String, String> tags = new HashMap<>();
  private final Map<String, String> names = new HashMap<>();
  private static final long LIGHT = 10 * 60 * 1000L;
  private List<String> keys = new ArrayList<>();
  private String config = "";
  private volatile boolean searching;
  private int moves;

  /** Full checks in a row that did not help. */
  private int searches;

  /** A full check was started and has not finished. */
  private boolean unfinished;

  private long lastSearch;
  private volatile long lastLight;
  private ScheduledFuture<?> watcher;
  private long[] counters;
  private boolean suspect;
  private long lastSuspect;

  private void updateActual() {
    String tag = server.pulseCurrent();
    actual = names.getOrDefault(tag, "");
    actualKey = tag.isEmpty() ? "" : keys.get(Integer.parseInt(tag.substring(1)));
    notifyState(actual.isEmpty() ? "Подключено" : "Подключено · " + actual);
  }

  private android.app.Notification notification(String text) {
    return new android.app.Notification.Builder(this, "vpn")
        .setContentTitle("Pulse VPN")
        .setContentText(text)
        .setOnlyAlertOnce(true)
        .setSmallIcon(R.drawable.status_pulse)
        .addAction(
            new android.app.Notification.Action.Builder(
                    (android.graphics.drawable.Icon) null,
                    "Отключить",
                    PendingIntent.getService(
                        this,
                        1,
                        new Intent(this, Tunnel.class).setAction(STOP),
                        PendingIntent.FLAG_IMMUTABLE))
                .build())
        .setContentIntent(
            PendingIntent.getActivity(
                this, 0, new Intent(this, Main.class), PendingIntent.FLAG_IMMUTABLE))
        .setOngoing(true)
        .build();
  }

  private String shown = "";

  private void notifyState(String text) {
    if (closed || text.equals(shown)) return;
    shown = text;
    getSystemService(NotificationManager.class).notify(1, notification(text));
  }

  // Automatic mode. Everything below runs on the worker thread.

  private boolean automatic() {
    return Profile.prefs(this).getString("selected", "").isEmpty();
  }

  private void startAuto() {
    Finder.load(this);
    moves = searches = 0;
    actualKey = "";
    List<String> order = Finder.auto.order(keys, System.currentTimeMillis());
    if (!order.isEmpty()) use(order.get(0));
    if (order.isEmpty() || System.currentTimeMillis() - Finder.lastFull > Auto.FULL) search(null);
  }

  /** Moves the running tunnel to another server and checks it. */
  private void use(String key) {
    String tag = tags.get(key);
    if (tag == null || !server.pulseSelect(tag)) return;
    actualKey = key;
    actual = names.getOrDefault(tag, "");
    Journal.add(this, "Автовыбор · " + actual);
    if (since == 0) status = "Проверка сервера…";
    schedule(0);
  }

  /** Measures servers in the background, all of them when subset is null. */
  private void search(Collection<String> subset) {
    if (searching || closed) return;
    if (Finder.running()) {
      // A check started from the list is measuring the same servers.
      if (subset != null) return;
      Finder.cancel();
    }
    searching = true;
    boolean quick = subset == null && since == 0 && actualKey.isEmpty();
    lastLight = SystemClock.elapsedRealtime();
    if (subset == null) {
      lastSearch = lastLight;
      unfinished = true;
    }
    if (quick) status = "Ищу быстрый сервер…";
    String profile = config;
    List<String> all = keys;
    Finder.queue.execute(
        () -> {
          int alive = -1;
          try {
            if (!closed)
              alive =
                  Finder.scan(
                      this,
                      profile,
                      all,
                      subset,
                      quick ? () -> worker.execute(() -> found(false, 0)) : null);
          } catch (Exception e) {
            Journal.error(this, "Автовыбор", e);
          }
          int result = alive;
          worker.execute(
              () -> {
                if (subset == null && result >= 0) unfinished = false;
                found(true, result);
              });
        });
  }

  /** Looks at new measurements made outside the tunnel. */
  static void reconsider() {
    Tunnel t = running;
    if (t != null) worker.execute(() -> t.found(false, 0));
  }

  private static volatile Tunnel running;

  private void found(boolean finished, int alive) {
    if (finished) searching = false;
    if (closed || !ready || !automatic()) return;
    String current = since == 0 && !verified() ? null : actualKey;
    String best = Finder.auto.better(current, keys, System.currentTimeMillis());
    if (best != null) {
      moves = 0;
      if (!best.equals(actualKey)) use(best);
      else if (since == 0) schedule(0);
    } else if (finished && since == 0) {
      // Nothing better was found: keep trying the current one, the network itself may be down.
      schedule(alive > 0 ? 0 : 2);
    }
  }

  private boolean verified() {
    return !actualKey.isEmpty() && Finder.auto.delay(actualKey, System.currentTimeMillis()) > 0;
  }

  /** The current server is silent. Returns true when another one is being tried. */
  private boolean failover() {
    if (currentNetwork == null) return false;
    long now = System.currentTimeMillis();
    if (!actualKey.isEmpty()) Finder.auto.fail(actualKey, now);
    List<String> order = Finder.auto.order(keys, now);
    if (!order.isEmpty() && moves < 4) {
      moves++;
      since = 0;
      status = "Сервер не отвечает, меняю…";
      use(order.get(0));
      return true;
    }
    // Any server may come back first, so look at all of them again, less often with time.
    long pause = Math.min(300, 10L << Math.min(searches, 5)) * 1000;
    if (lastSearch == 0 || SystemClock.elapsedRealtime() - lastSearch > pause) {
      moves = 0;
      since = 0;
      actualKey = "";
      searches++;
      search(null);
      return searching;
    }
    return false;
  }

  /** Every ten minutes with the screen on, looks whether one of the best servers became faster. */
  private void refine() {
    if (searching || SystemClock.elapsedRealtime() - lastLight < LIGHT) return;
    if (!getSystemService(PowerManager.class).isInteractive()) return;
    List<String> order = Finder.auto.order(keys, System.currentTimeMillis());
    Set<String> subset = new HashSet<>(order.subList(0, Math.min(10, order.size())));
    subset.add(actualKey);
    search(unfinished || order.size() < 3 ? null : subset);
  }

  /**
   * Notices a server that stopped answering between the regular checks: requests go out and nothing
   * comes back. This only asks for a check, so a wrong guess costs one request.
   */
  private void watch() {
    int uid = android.os.Process.myUid();
    long[] now = {
      TrafficStats.getUidTxBytes(uid),
      TrafficStats.getUidRxBytes(uid),
      TrafficStats.getUidRxPackets(uid)
    };
    long[] was = counters;
    counters = now;
    if (closed || was == null || since == 0 || searching) return;
    long[] d = new long[3];
    for (int i = 0; i < 3; i++) d[i] = now[i] - was[i];
    long time = SystemClock.elapsedRealtime();
    if (!Auto.silent(d[0], d[1], d[2]) || time - lastSuspect < 20_000) return;
    lastSuspect = time;
    suspect = true;
    schedule(0);
  }

  static volatile long since;
  static final String STOP = "io.sqwatik.pulse.STOP";
  static final ScheduledExecutorService worker = Executors.newSingleThreadScheduledExecutor();
  private CommandServer server;
  private ParcelFileDescriptor tun;
  private ConnectivityManager networks;
  private ConnectivityManager.NetworkCallback monitor;
  private HandlerThread callbacks;
  private volatile boolean closed;
  private ScheduledFuture<?> pending;
  private int failures;
  private volatile Network currentNetwork;
  private volatile boolean ready;
  private final BroadcastReceiver wake =
      new BroadcastReceiver() {
        public void onReceive(Context c, Intent intent) {
          if (ready && !closed) {
            Journal.add(c, "Выход из сна");
            schedule(1);
          }
        }
      };

  @Override
  public void onCreate() {
    super.onCreate();
    IntentFilter filter = new IntentFilter(Intent.ACTION_SCREEN_ON);
    if (Build.VERSION.SDK_INT >= 33) registerReceiver(wake, filter, Context.RECEIVER_NOT_EXPORTED);
    else registerReceiver(wake, filter);
  }

  private synchronized void schedule(long seconds) {
    if (closed || !ready) return;
    if (pending != null) pending.cancel(false);
    pending = worker.schedule(this::check, seconds, TimeUnit.SECONDS);
  }

  private void check() {
    if (closed || server == null) return;
    // The first scan reports itself as soon as there is a server to use.
    if (searching && automatic() && actualKey.isEmpty()) return;
    long start = SystemClock.elapsedRealtime();
    boolean doubted = suspect;
    suspect = false;
    try {
      try {
        server.pulseCheck(false);
      } catch (Exception e) {
        if (closed) return;
        // Silent traffic already was the first sign, so a second address is not worth the wait.
        if (doubted && automatic()) throw e;
        Journal.error(this, "Проверка 1", e);
        server.pulseCheck(true);
      }
      synchronized (this) {
        if (closed) return;
        if (since == 0) {
          since = SystemClock.elapsedRealtime();
          Journal.add(this, "Маршрут доступен · " + (since - start) + " мс");
        }
        updateActual();
        failures = 0;
        moves = searches = 0;
        status = "Подключено";
        if (automatic()) refine();
        schedule(Profile.prefs(this).getInt("interval", 60));
      }
    } catch (Exception e) {
      if (closed) return;
      since = 0;
      if (currentNetwork == null) {
        // Not the server's fault; the network callback wakes this up earlier.
        status = "Ожидание сети…";
        schedule(30);
        return;
      }
      failures++;
      if (automatic() && failover()) {
        Journal.error(this, "Сервер не отвечает", e);
        return;
      }
      int delay = Math.min(automatic() ? 30 : 60, 2 << Math.min(failures - 1, 5));
      status = "Нет связи · повтор через " + delay + " с";
      notifyState("Нет связи");
      Journal.error(this, "Проверка 2 · попытка " + failures + " · повтор " + delay + " с", e);
      if (failures == 2 || failures % 5 == 0) server.resetNetwork();
      schedule(delay);
    }
  }

  @Override
  public int onStartCommand(Intent intent, int flags, int id) {
    if (intent != null && STOP.equals(intent.getAction())) {
      shutdown();
      return START_NOT_STICKY;
    }
    if (intent != null && SELECT.equals(intent.getAction())) {
      if (active && !closed)
        worker.execute(
            () -> {
              if (!ready || closed) return;
              String key = Profile.prefs(this).getString("selected", "");
              String tag = key.isEmpty() ? "auto" : tags.get(key);
              if (tag != null && server.pulseSelect(tag)) {
                actual = "";
                actualKey = key;
                since = 0;
                failures = 0;
                status = "Смена сервера…";
                Journal.add(this, status);
                if (key.isEmpty()) startAuto();
                else schedule(0);
              } else {
                Journal.add(this, "Сервер вне активного профиля");
                new Handler(Looper.getMainLooper())
                    .post(
                        () ->
                            android.widget.Toast.makeText(
                                    this,
                                    "Для нового профиля переподключите VPN",
                                    android.widget.Toast.LENGTH_LONG)
                                .show());
              }
            });
      else if (!active) stopSelf(id);
      return START_NOT_STICKY;
    }
    if (active) return START_NOT_STICKY;
    closed = false;
    active = true;
    failures = 0;
    Journal.add(this, "Запуск VPN · Android " + Build.VERSION.SDK_INT);
    status = "Подключение…";
    networks = getSystemService(ConnectivityManager.class);
    NotificationManager nm = getSystemService(NotificationManager.class);
    nm.createNotificationChannel(
        new NotificationChannel("vpn", "VPN", NotificationManager.IMPORTANCE_LOW));
    shown = "Подключение…";
    startForeground(1, notification(shown));
    worker.execute(
        () -> {
          try {
            org.json.JSONObject profile = Profile.current(this);
            org.json.JSONArray nodes = profile.getJSONArray("nodes");
            tags.clear();
            names.clear();
            keys = Finder.keys(nodes);
            searching = false;
            for (int i = 0; i < nodes.length(); i++) {
              org.json.JSONObject n = nodes.getJSONObject(i);
              tags.putIfAbsent(n.getString("key"), "n" + i);
              names.put("n" + i, n.optString("name"));
            }
            config = profile.getJSONObject("config").toString();
            if (closed) return;
            SetupOptions opts = new SetupOptions();
            opts.setBasePath(getFilesDir().toString());
            opts.setWorkingPath(getFilesDir().toString());
            opts.setTempPath(getCacheDir().toString());
            opts.setFixAndroidStack(true);
            opts.setLogMaxLines(100);
            Libbox.setup(opts);
            server = Libbox.newCommandServer(this, this);
            server.startOrReloadService(config, new OverrideOptions());
            if (tun == null) throw new IOException();
            if (!closed) {
              Journal.add(this, "TUN открыт · проверка маршрута");
              ready = true;
              running = this;
              counters = null;
              watcher = worker.scheduleWithFixedDelay(this::watch, 3, 3, TimeUnit.SECONDS);
              status = "Проверка сервера…";
              if (automatic()) startAuto();
              else schedule(0);
            }
          } catch (Exception e) {
            Journal.error(this, "Запуск VPN", e);
            status = "Ошибка подключения. Проверьте сервер и маршруты";
            android.util.Log.w("Pulse", "VPN startup failed: " + e.getClass().getSimpleName());
            shutdown();
          }
        });
    return START_NOT_STICKY;
  }

  @Override
  public void onRevoke() {
    shutdown();
  }

  @Override
  public void onDestroy() {
    shutdown();
    unregisterReceiver(wake);
    super.onDestroy();
  }

  // Android holds a binding until the VPN file descriptor is released.
  private synchronized void shutdown() {
    if (closed) return;
    closed = true;
    ready = false;
    running = null;
    if (pending != null) pending.cancel(false);
    if (watcher != null) watcher.cancel(false);
    if (searching) Finder.cancel();
    Journal.add(this, "Остановка VPN");
    since = 0;
    worker.execute(
        () -> {
          if (server != null) {
            try {
              server.closeService();
            } catch (Exception ignored) {
              Journal.error(this, "Сервис", ignored);
            }
            server.close();
          }
          if (tun != null)
            try {
              tun.close();
            } catch (IOException ignored) {
              Journal.error(this, "TUN", ignored);
            }
          if (!status.startsWith("Ошибка")) status = "Отключено";
          server = null;
          tun = null;
          stopForeground(STOP_FOREGROUND_REMOVE);
          stopSelf();
          actual = actualKey = "";
          active = false;
        });
  }

  public int openTun(TunOptions opts) throws Exception {
    if (closed || prepare(this) != null) throw new IOException();
    Builder b = new Builder().setSession("Pulse").setMtu(opts.getMTU());
    // Inherit metering from the physical network so Data Saver allows push on Wi-Fi.
    if (Build.VERSION.SDK_INT >= 29) b.setMetered(false);
    RoutePrefixIterator addresses = opts.getInet4Address();
    while (addresses.hasNext()) {
      RoutePrefix p = addresses.next();
      b.addAddress(p.address(), p.prefix());
    }
    b.addRoute("0.0.0.0", 0).addDnsServer(opts.getDNSServerAddress().getValue());
    RoutePrefixIterator v6 = opts.getInet6Address();
    if (v6.hasNext()) {
      while (v6.hasNext()) {
        RoutePrefix p = v6.next();
        b.addAddress(p.address(), p.prefix());
      }
      b.addRoute("::", 0);
    }
    StringIterator allowed = opts.getIncludePackage(), bypass = opts.getExcludePackage();
    if (allowed.hasNext()) {
      while (allowed.hasNext()) b.addAllowedApplication(allowed.next());
    } else {
      b.addDisallowedApplication(getPackageName());
      while (bypass.hasNext()) b.addDisallowedApplication(bypass.next());
    }
    tun = b.establish();
    if (tun == null) throw new IOException();
    return tun.getFd();
  }

  public boolean usePlatformAutoDetectInterfaceControl() {
    return true;
  }

  public void autoDetectInterfaceControl(int fd) throws Exception {
    if (!protect(fd)) throw new IOException();
  }

  public void startDefaultInterfaceMonitor(InterfaceUpdateListener listener) {
    monitor =
        new ConnectivityManager.NetworkCallback() {
          @Override
          public void onLinkPropertiesChanged(Network n, LinkProperties lp) {
            try {
              if (closed || monitor != this) return;
              boolean changed = !n.equals(currentNetwork);
              currentNetwork = n;
              String name = lp.getInterfaceName();
              java.net.NetworkInterface iface = java.net.NetworkInterface.getByName(name);
              if (iface != null && !closed)
                listener.updateDefaultInterface(name, iface.getIndex(), metered(n), false);
              if (changed) {
                Journal.add(Tunnel.this, "Сеть доступна");
                failures = moves = searches = 0;
                if (ready) {
                  since = 0;
                  status = "Проверка сети…";
                  // Another network may prefer another server.
                  lastLight = lastSearch = 0;
                  schedule(1);
                }
              }
            } catch (Exception ignored) {
              Journal.error(Tunnel.this, "Интерфейс", ignored);
            }
          }

          @Override
          public void onLost(Network n) {
            if (closed || monitor != this || !n.equals(currentNetwork)) return;
            currentNetwork = null;
            Finder.cancel();
            since = 0;
            status = "Ожидание сети…";
            Journal.add(Tunnel.this, status);
            listener.updateDefaultInterface("", -1, false, false);
          }
        };
    // The default network turns into our own VPN once it is up, so follow the one underneath.
    NetworkRequest physical =
        new NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_RESTRICTED)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build();
    callbacks = new HandlerThread("network");
    callbacks.start();
    if (Build.VERSION.SDK_INT >= 31)
      networks.registerBestMatchingNetworkCallback(
          physical, monitor, new Handler(callbacks.getLooper()));
    else networks.requestNetwork(physical, monitor, new Handler(callbacks.getLooper()));
  }

  private boolean metered(Network n) {
    NetworkCapabilities caps = networks.getNetworkCapabilities(n);
    return caps == null || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED);
  }

  public void closeDefaultInterfaceMonitor(InterfaceUpdateListener listener) {
    if (monitor != null) {
      networks.unregisterNetworkCallback(monitor);
      callbacks.quitSafely();
    }
    monitor = null;
  }

  static StringIterator strings(List<String> values) {
    return new StringIterator() {
      int i;

      public boolean hasNext() {
        return i < values.size();
      }

      public int len() {
        return values.size() - i;
      }

      public String next() {
        return values.get(i++);
      }
    };
  }

  public NetworkInterfaceIterator getInterfaces() throws Exception {
    List<NetworkInterface> result = new ArrayList<>();
    for (Network network : networks.getAllNetworks()) {
      LinkProperties lp = networks.getLinkProperties(network);
      NetworkCapabilities caps = networks.getNetworkCapabilities(network);
      if (lp == null
          || caps == null
          || lp.getInterfaceName() == null
          || !caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)) continue;
      java.net.NetworkInterface device = java.net.NetworkInterface.getByName(lp.getInterfaceName());
      if (device == null) continue;
      NetworkInterface entry = new NetworkInterface();
      entry.setName(device.getName());
      entry.setIndex(device.getIndex());
      entry.setMTU(device.getMTU());
      entry.setFlags(android.system.OsConstants.IFF_UP | android.system.OsConstants.IFF_RUNNING);
      entry.setType(
          caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
              ? Libbox.InterfaceTypeWIFI
              : caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR)
                  ? Libbox.InterfaceTypeCellular
                  : Libbox.InterfaceTypeOther);
      entry.setMetered(!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED));
      List<String> addresses = new ArrayList<>(), dns = new ArrayList<>();
      for (LinkAddress a : lp.getLinkAddresses())
        addresses.add(a.getAddress().getHostAddress().split("%")[0] + "/" + a.getPrefixLength());
      for (java.net.InetAddress a : lp.getDnsServers()) dns.add(a.getHostAddress());
      entry.setAddresses(strings(addresses));
      entry.setDNSServer(strings(dns));
      result.add(entry);
    }
    Iterator<NetworkInterface> it = result.iterator();
    return new NetworkInterfaceIterator() {
      public boolean hasNext() {
        return it.hasNext();
      }

      public NetworkInterface next() {
        return it.next();
      }
    };
  }

  public void serviceStop() {
    shutdown();
  }

  public void serviceReload() {}

  public void setSystemProxyEnabled(boolean enabled) {}

  public SystemProxyStatus getSystemProxyStatus() {
    return new SystemProxyStatus();
  }

  public void writeDebugMessage(String message) {}

  public boolean useProcFS() {
    return Build.VERSION.SDK_INT < 29;
  }

  public boolean underNetworkExtension() {
    return false;
  }

  public boolean includeAllNetworks() {
    return false;
  }

  public LocalDNSTransport localDNSTransport() {
    return null;
  }

  public void clearDNSCache() {}

  public StringIterator systemCertificates() {
    return strings(Collections.emptyList());
  }

  public WIFIState readWIFIState() {
    return null;
  }

  public ConnectionOwner findConnectionOwner(int p, String s, int sp, String d, int dp)
      throws Exception {
    if (Build.VERSION.SDK_INT < 29) throw new IOException();
    int uid =
        networks.getConnectionOwnerUid(
            p, new java.net.InetSocketAddress(s, sp), new java.net.InetSocketAddress(d, dp));
    if (uid < 0) throw new IOException("Unknown connection");
    ConnectionOwner owner = new ConnectionOwner();
    owner.setUserId(uid);
    String[] packages = getPackageManager().getPackagesForUid(uid);
    if (packages != null) owner.setAndroidPackageNames(strings(Arrays.asList(packages)));
    return owner;
  }

  public void sendNotification(io.nekohasekai.libbox.Notification n) {}
}
