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

  /** Checks running at once, unless the settings say otherwise. */
  static final int THREADS = 48;

  private static volatile boolean stop;
  private static boolean loaded;
  private static final int FINALISTS = 8, SAMPLES = 3, QUICK_MS = 400;

  /** A check that takes longer than this no longer holds up the next ones. */
  private static final int SLOT_MS = 600;

  /** Silent servers kept waiting at the same time. */
  private static final int WAITING = 240;

  /** Cores that are still closing after their scan has finished also count. */
  private static final Semaphore cores = new Semaphore(2);

  /** One request to a server; the answer arrives in the queue of its scan. */
  private static final class Check {
    final int server;
    final boolean last;
    final long start = SystemClock.elapsedRealtime();
    int ms;
    long took;

    /** Nobody waits for the answer any more. */
    boolean late;

    Check(int server, boolean last) {
      this.server = server;
      this.last = last;
    }
  }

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

    int threads = p.getInt("threads", THREADS);
    done.set(0);
    total = order.size();
    version++;
    ExecutorService pool = Executors.newCachedThreadPool();
    PulseProber core = null;
    boolean admitted = false;
    try {
      while (!(admitted = cores.tryAcquire(25, TimeUnit.MILLISECONDS))) if (stop) return -1;
      core = Libbox.newPulseProber(config);
      PulseProber prober = core;
      BlockingQueue<Check> answers = new LinkedBlockingQueue<>();
      java.util.function.BiConsumer<Check, List<Check>> launch =
          (check, list) -> {
            list.add(check);
            pool.execute(
                () -> {
                  int ms = -1;
                  try {
                    ms = prober.delay("n" + check.server, timeout);
                  } finally {
                    check.ms = ms;
                    check.took = SystemClock.elapsedRealtime() - check.start;
                    answers.add(check);
                  }
                });
          };

      Map<String, Integer> results = new HashMap<>();
      Map<String, List<Integer>> finals = null;
      List<Check> waiting = new ArrayList<>();
      List<Long> times = new ArrayList<>();
      int next = 0, silent = 0;
      long first = 0;
      while (true) {
        long t = SystemClock.elapsedRealtime();
        // Servers that have been silent for a while give their place to the next ones.
        int busy = 0;
        for (Check check : waiting) if (t - check.start < SLOT_MS) busy++;
        while (next < order.size() && busy < threads && waiting.size() + silent < WAITING) {
          launch.accept(new Check(order.get(next++), false), waiting);
          busy++;
        }

        // The rest is measured without load, while the silent servers get their time.
        if (finals == null && next == order.size() && busy == 0) {
          boolean pending = !waiting.isEmpty();
          if (times.size() >= FINALISTS || !pending && !times.isEmpty()) {
            finals = new HashMap<>();
            List<String> best = auto.order(results.keySet(), System.currentTimeMillis());
            String current = Tunnel.actualKey;
            for (String key : best) {
              // The server in use takes part as well: a delay measured under load is unfair to it.
              if (finals.size() >= FINALISTS && !key.equals(current)) continue;
              finals.put(key, new ArrayList<>());
              launch.accept(new Check(index.get(key), true), waiting);
            }
          }
        }
        if (waiting.isEmpty() && next == order.size()) break;

        Check check = answers.poll(25, TimeUnit.MILLISECONDS);
        if (stop) return -1;
        for (; check != null; check = answers.poll()) {
          String key = keys.get(check.server);
          if (check.late) silent--;
          else waiting.remove(check);
          if (check.last) {
            if (check.late) continue;
            if (again(finals.get(key), check.ms))
              launch.accept(new Check(check.server, true), waiting);
            continue;
          }
          if (!check.late) done.incrementAndGet();
          results.put(key, check.ms);
          version++;
          if (check.ms < 0) continue;
          times.add(check.took);
          auto.put(key, check.ms, System.currentTimeMillis());
          if (first == 0) first = SystemClock.elapsedRealtime();
        }

        t = SystemClock.elapsedRealtime();
        int patience = Auto.patience(times, timeout);
        List<Check> repeat = new ArrayList<>();
        for (Iterator<Check> it = waiting.iterator(); it.hasNext(); ) {
          Check slow = it.next();
          if (t - slow.start < patience) continue;
          it.remove();
          silent++;
          slow.late = true;
          String key = keys.get(slow.server);
          if (slow.last) {
            if (again(finals.get(key), -1)) repeat.add(new Check(slow.server, true));
          } else {
            results.put(key, -1);
            done.incrementAndGet();
            version++;
          }
        }
        for (Check one : repeat) launch.accept(one, waiting);
        if (quick != null && first != 0 && t - first >= QUICK_MS) {
          quick.run();
          quick = null;
          // From here on the connection matters more than the rest of the list.
          threads = Math.max(8, threads / 3);
        }
      }

      now = System.currentTimeMillis();
      int alive = times.size();
      if (alive == 0) auto.forgive(); // The whole network is down, the servers are not to blame.
      else {
        for (Map.Entry<String, Integer> r : results.entrySet())
          if (r.getValue() < 0) auto.fail(r.getKey(), now);
        for (Map.Entry<String, List<Integer>> r : finals.entrySet()) {
          List<Integer> samples = r.getValue();
          int tries = samples.size();
          samples.removeIf(ms -> ms < 0);
          int lost = tries - samples.size();
          // Answering once and then going silent twice is not a usable server. The first answer is
          // left out: it was measured under load.
          auto.put(r.getKey(), samples.isEmpty() ? -1 : Auto.median(samples) + lost * 300, now);
        }
        version++;
        SharedPreferences.Editor edit = p.edit().putString("marks", auto.save());
        if (subset == null) {
          lastFull = now;
          edit.putLong("scanned", lastFull);
        }
        List<String> top = auto.order(index.keySet(), now);
        edit.putString(
            "prefer", new JSONArray(top.subList(0, Math.min(25, top.size()))).toString());
        edit.apply();
      }
      if (subset == null)
        Journal.add(c, "Проверка серверов · доступны " + alive + " из " + order.size());
      return alive;
    } finally {
      close(pool, core, admitted, timeout);
      total = 0;
      version++;
    }
  }

  /** Adds a sample of a finalist; true when one more is needed. Two silences are enough. */
  private static boolean again(List<Integer> samples, int ms) {
    samples.add(ms);
    return samples.size() < SAMPLES && Collections.frequency(samples, -1) < 2;
  }

  /** Lets the forgotten requests end by themselves, so that the result does not wait for them. */
  private static void close(ExecutorService pool, PulseProber core, boolean admitted, int timeout) {
    pool.shutdown();
    if (!admitted) return;
    new Thread(
            () -> {
              try {
                pool.awaitTermination(timeout + 1000L, TimeUnit.MILLISECONDS);
              } catch (InterruptedException ignored) {
                // Nobody interrupts this thread; closing early is safe as well.
              } finally {
                try {
                  if (core != null) core.close();
                } finally {
                  cores.release();
                }
              }
            },
            "pulse-close")
        .start();
  }
}
