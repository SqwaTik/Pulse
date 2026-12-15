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
  static volatile String actual = "";
  static final String SELECT = "io.sqwatik.pulse.SELECT";
  private final Map<String, String> tags = new HashMap<>();
  private final Map<String, String> names = new HashMap<>();

  private void updateActual() {
    actual = names.getOrDefault(server.pulseCurrent(), "");
  }

  static volatile long since;
  static final String STOP = "io.sqwatik.pulse.STOP";
  static final ScheduledExecutorService worker = Executors.newSingleThreadScheduledExecutor();
  private CommandServer server;
  private ParcelFileDescriptor tun;
  private ConnectivityManager networks;
  private ConnectivityManager.NetworkCallback monitor;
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
    long start = SystemClock.elapsedRealtime();
    try {
      try {
        server.pulseCheck(false);
      } catch (Exception e) {
        if (closed) return;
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
        status = "Подключено";
        schedule(Profile.prefs(this).getInt("interval", 60));
      }
    } catch (Exception e) {
      if (closed) return;
      since = 0;
      failures++;
      int delay = Math.min(60, 2 << Math.min(failures - 1, 5));
      status = "Нет связи · повтор через " + delay + " с";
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
                since = 0;
                failures = 0;
                status = "Смена сервера…";
                Journal.add(this, status);
                schedule(0);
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
    startForeground(
        1,
        new android.app.Notification.Builder(this, "vpn")
            .setContentTitle("Pulse VPN")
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
            .build());
    worker.execute(
        () -> {
          try {
            org.json.JSONObject profile = Profile.current(this);
            org.json.JSONArray nodes = profile.getJSONArray("nodes");
            tags.clear();
            names.clear();
            for (int i = 0; i < nodes.length(); i++) {
              org.json.JSONObject n = nodes.getJSONObject(i);
              tags.put(n.getString("key"), "n" + i);
              names.put("n" + i, n.optString("name"));
            }
            String config = profile.getJSONObject("config").toString();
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
              status = "Проверка сервера…";
              schedule(0);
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
    if (pending != null) pending.cancel(false);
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
          actual = "";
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
              if (closed || monitor != this || !n.equals(networks.getActiveNetwork())) return;
              boolean changed = !n.equals(currentNetwork);
              currentNetwork = n;
              String name = lp.getInterfaceName();
              java.net.NetworkInterface iface = java.net.NetworkInterface.getByName(name);
              if (iface != null && !closed)
                listener.updateDefaultInterface(
                    name, iface.getIndex(), networks.isActiveNetworkMetered(), false);
              if (changed) {
                Journal.add(Tunnel.this, "Сеть доступна");
                if (ready) {
                  since = 0;
                  status = "Проверка сети…";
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
            since = 0;
            status = "Ожидание сети…";
            Journal.add(Tunnel.this, status);
            listener.updateDefaultInterface("", -1, false, false);
          }
        };
    networks.registerDefaultNetworkCallback(monitor);
  }

  public void closeDefaultInterfaceMonitor(InterfaceUpdateListener listener) {
    if (monitor != null) networks.unregisterNetworkCallback(monitor);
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
