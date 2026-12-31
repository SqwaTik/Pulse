package io.sqwatik.pulse;

import android.content.*;
import android.os.*;
import io.nekohasekai.libbox.*;
import java.util.*;
import java.util.concurrent.*;
import org.json.*;

/** Measures servers for the list and for automatic mode. One scan runs at a time. */
final class Finder {
  static final Auto auto = new Auto();
  static final ExecutorService queue = Executors.newSingleThreadExecutor();
  static volatile int total;
  static final java.util.concurrent.atomic.AtomicInteger done =
      new java.util.concurrent.atomic.AtomicInteger();
  static volatile long lastFull;

  /** Grows with every measurement, so the interface knows when to redraw. */
  static volatile int version;

  private static volatile boolean stop;
  private static boolean loaded;
  private static final int FINALISTS = 8, QUICK_MS = 1200;

  static synchronized void load(Context c) {
    if (loaded) return;
    loaded = true;
    SharedPreferences p = Profile.prefs(c);
    auto.load(p.getString("marks", ""));
    lastFull = p.getLong("scanned", 0);
  }

  static boolean running() {
    return total > 0;
  }

  static void cancel() {
    stop = true;
  }

  static List<String> keys(JSONArray nodes) {
    List<String> keys = new ArrayList<>();
    for (int i = 0; i < nodes.length(); i++) keys.add(nodes.optJSONObject(i).optString("key"));
    return keys;
  }

  /**
   * Checks the given servers, then measures the fastest again without the load of the first pass.
   *
   * @param keys every server of the profile, the position is its outbound number
   * @param subset servers to check, null for all
   * @param quick called once when there is something good enough to connect to
   * @return number of servers that answered, -1 if the scan was cancelled
   */
  static int scan(
      Context c, String config, List<String> keys, Collection<String> subset, Runnable quick)
      throws Exception {
    load(c);
    stop = false;
    SharedPreferences p = Profile.prefs(c);
    int timeout = p.getInt("timeout", 3000);
    List<Integer> order = new ArrayList<>();
    // Servers that were fast before go first, so connecting does not wait for the whole list.
    long now = System.currentTimeMillis();
    Map<String, Integer> index = new HashMap<>();
    for (int i = 0; i < keys.size(); i++) index.putIfAbsent(keys.get(i), i);
    for (String key : auto.order(index.keySet(), now)) order.add(index.get(key));
    Set<Integer> seen = new HashSet<>(order);
    for (int i : index.values()) if (!seen.contains(i)) order.add(i);
    if (subset != null) order.removeIf(i -> !subset.contains(keys.get(i)));
    if (order.isEmpty()) return 0;

    done.set(0);
    total = order.size();
    version++;
    PulseProber core = null;
    ExecutorService pool =
        Executors.newFixedThreadPool(Math.min(order.size(), p.getInt("threads", 48)));
    try {
      core = Libbox.newPulseProber(config);
      PulseProber prober = core;
      Map<String, Integer> results = new ConcurrentHashMap<>();
      CountDownLatch left = new CountDownLatch(order.size());
      for (int i : order)
        pool.execute(
            () -> {
              try {
                if (stop) return;
                int ms = prober.delay("n" + i, timeout);
                if (stop) return;
                results.put(keys.get(i), ms);
                if (ms >= 0) auto.put(keys.get(i), ms, System.currentTimeMillis());
                done.incrementAndGet();
                version++;
              } finally {
                left.countDown();
              }
            });
      long first = 0;
      while (!left.await(100, TimeUnit.MILLISECONDS)) {
        if (stop || quick == null) continue;
        long t = SystemClock.elapsedRealtime();
        if (first == 0 && results.values().stream().anyMatch(ms -> ms >= 0)) first = t;
        if (first != 0 && t - first > QUICK_MS) {
          quick.run();
          quick = null;
        }
      }
      if (stop) return -1;

      now = System.currentTimeMillis();
      int alive = 0;
      for (int ms : results.values()) if (ms >= 0) alive++;
      if (alive == 0) auto.forgive(); // The whole network is down, the servers are not to blame.
      else
        for (Map.Entry<String, Integer> r : results.entrySet())
          if (r.getValue() < 0) auto.fail(r.getKey(), now);

      if (alive > 0) {
        Map<String, Integer> finals = new ConcurrentHashMap<>();
        List<Future<?>> checks = new ArrayList<>();
        List<String> best = auto.order(results.keySet(), now);
        for (String key : best.subList(0, Math.min(FINALISTS, best.size())))
          checks.add(
              pool.submit(
                  () -> {
                    List<Integer> samples = new ArrayList<>();
                    samples.add(results.get(key));
                    int lost = 0;
                    for (int k = 0; k < 2 && !stop; k++) {
                      int ms = prober.delay("n" + index.get(key), timeout);
                      if (ms >= 0) samples.add(ms);
                      else lost++;
                    }
                    // Answering once and then going silent twice is not a usable server.
                    finals.put(key, lost == 2 ? -1 : Auto.median(samples) + lost * 300);
                  }));
        for (Future<?> check : checks) check.get();
        // A scan cut short by a lost network must not mark servers as silent.
        if (stop) return -1;
        finals.forEach((key, ms) -> auto.put(key, ms, System.currentTimeMillis()));
        version++;
        SharedPreferences.Editor edit = p.edit().putString("marks", auto.save());
        if (subset == null) {
          lastFull = System.currentTimeMillis();
          edit.putLong("scanned", lastFull);
        }
        List<String> top = auto.order(index.keySet(), System.currentTimeMillis());
        edit.putString(
            "prefer", new JSONArray(top.subList(0, Math.min(25, top.size()))).toString());
        edit.apply();
      }
      if (subset == null)
        Journal.add(c, "Проверка серверов · доступны " + alive + " из " + order.size());
      return alive;
    } finally {
      pool.shutdownNow();
      pool.awaitTermination(timeout + 1000L, TimeUnit.MILLISECONDS);
      if (core != null) core.close();
      total = 0;
      version++;
    }
  }
}
