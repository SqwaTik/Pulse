package io.sqwatik.pulse;

import android.app.*;
import android.content.Intent;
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
  static volatile long since;
  static final String STOP = "io.sqwatik.pulse.STOP";
  static final ExecutorService worker = Executors.newSingleThreadExecutor();
  private CommandServer server;
  private ParcelFileDescriptor tun;
  private ConnectivityManager networks;
  private ConnectivityManager.NetworkCallback monitor;
  private volatile boolean closed;

  @Override
  public int onStartCommand(Intent intent, int flags, int id) {
    if (intent != null && STOP.equals(intent.getAction())) {
      shutdown();
      return START_NOT_STICKY;
    }
    if (active) return START_NOT_STICKY;
    closed = false;
    active = true;
    status = "Подключение…";
    networks = getSystemService(ConnectivityManager.class);
    NotificationManager nm = getSystemService(NotificationManager.class);
    nm.createNotificationChannel(
        new NotificationChannel("vpn", "VPN", NotificationManager.IMPORTANCE_LOW));
    startForeground(
        1,
        new android.app.Notification.Builder(this, "vpn")
            .setContentTitle("Pulse VPN")
            .setSmallIcon(R.drawable.pulse)
            .setContentIntent(
                PendingIntent.getActivity(
                    this, 0, new Intent(this, Main.class), PendingIntent.FLAG_IMMUTABLE))
            .setOngoing(true)
            .build());
    worker.execute(
        () -> {
          try {
            String config = Profile.current(this).getJSONObject("config").toString();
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
              since = SystemClock.elapsedRealtime();
              status = "Подключено";
            }
          } catch (Exception e) {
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
    super.onDestroy();
  }

  // Android holds a binding until the VPN file descriptor is released.
  private synchronized void shutdown() {
    if (closed) return;
    closed = true;
    since = 0;
    worker.execute(
        () -> {
          if (server != null) {
            try {
              server.closeService();
            } catch (Exception ignored) {
            }
            server.close();
          }
          if (tun != null)
            try {
              tun.close();
            } catch (IOException ignored) {
            }
          if (!status.startsWith("Ошибка")) status = "Отключено";
          server = null;
          tun = null;
          stopForeground(STOP_FOREGROUND_REMOVE);
          stopSelf();
          active = false;
        });
  }

  public int openTun(TunOptions opts) throws Exception {
    if (closed || prepare(this) != null) throw new IOException();
    Builder b = new Builder().setSession("Pulse").setMtu(opts.getMTU());
    RoutePrefixIterator addresses = opts.getInet4Address();
    while (addresses.hasNext()) {
      RoutePrefix p = addresses.next();
      b.addAddress(p.address(), p.prefix());
    }
    b.addRoute("0.0.0.0", 0).addDnsServer(opts.getDNSServerAddress().getValue());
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
              String name = lp.getInterfaceName();
              java.net.NetworkInterface iface = java.net.NetworkInterface.getByName(name);
              if (iface != null && !closed)
                listener.updateDefaultInterface(
                    name, iface.getIndex(), networks.isActiveNetworkMetered(), false);
            } catch (Exception ignored) {
            }
          }

          @Override
          public void onLost(Network n) {
            if (!closed) listener.updateDefaultInterface("", -1, false, false);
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
