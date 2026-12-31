package io.sqwatik.pulse;

import java.util.*;

/** Remembers how fast each server answered and decides which one automatic mode should use. */
final class Auto {
  static final long FRESH = 24 * 3600 * 1000L, FULL = 6 * 3600 * 1000L, PENALTY = 5 * 60 * 1000L;

  /** What a lost packet costs. */
  private static final int RESEND_MS = 1100;

  static final class Mark {
    final int ms;
    final long at;

    Mark(int ms, long at) {
      this.ms = ms;
      this.at = at;
    }
  }

  private final Map<String, Mark> marks = new HashMap<>();
  private final Map<String, Long> down = new HashMap<>();

  /** Records a measurement; a negative delay means the server did not answer. */
  synchronized void put(String key, int ms, long now) {
    if (ms < 0) fail(key, now);
    else {
      marks.put(key, new Mark(Math.max(1, ms), now));
      down.remove(key);
    }
  }

  synchronized void fail(String key, long now) {
    marks.remove(key);
    down.put(key, now);
  }

  /** The failures were caused by the network, not by the servers. */
  synchronized void forgive() {
    down.clear();
  }

  /** Delay in ms, -1 if the server did not answer, 0 if it is unknown. */
  synchronized int delay(String key, long now) {
    if (down.containsKey(key)) return -1;
    Mark m = marks.get(key);
    return m == null || now - m.at > FRESH || m.at > now ? 0 : m.ms;
  }

  /** Servers known to be alive, fastest first. */
  synchronized List<String> order(Collection<String> keys, long now) {
    Map<String, Integer> alive = new HashMap<>();
    for (String key : keys) {
      Long failed = down.get(key);
      if (failed != null && now - failed < PENALTY) continue;
      Mark m = marks.get(key);
      if (m != null && m.at <= now && now - m.at <= FRESH) alive.put(key, m.ms);
    }
    List<String> result = new ArrayList<>(alive.keySet());
    result.sort(Comparator.comparing((String k) -> alive.get(k)).thenComparing(k -> k));
    return result;
  }

  /**
   * The server to move to, or null to stay. A working server is left only for a clear gain, because
   * every move breaks open connections.
   */
  synchronized String better(String current, Collection<String> keys, long now) {
    List<String> order = order(keys, now);
    if (order.isEmpty() || order.get(0).equals(current)) return null;
    String best = order.get(0);
    if (current == null || !order.contains(current)) return best;
    int was = marks.get(current).ms, gain = was - marks.get(best).ms;
    return gain >= Math.max(40, was / 4) ? best : null;
  }

  /**
   * Whether data went out and only empty packets came back. The counters include headers, up to 80
   * bytes each: a server that only confirms packets does not answer, and equal amounts both ways
   * are connections being kept alive.
   */
  static boolean silent(long txBytes, long rxBytes, long rxPackets) {
    return txBytes - rxBytes > 200 && rxBytes <= rxPackets * 80;
  }

  /**
   * How long to wait for an answer. When most servers have answered, the others get the same time
   * and a resent packet on top, instead of the whole timeout.
   */
  static int patience(List<Long> times, int timeout) {
    if (times.size() < 5) return timeout;
    List<Long> sorted = new ArrayList<>(times);
    Collections.sort(sorted);
    long most = sorted.get(sorted.size() * 9 / 10) + RESEND_MS;
    return (int) Math.min(timeout, Math.max(timeout * 6L / 10, most));
  }

  static int median(List<Integer> samples) {
    List<Integer> sorted = new ArrayList<>(samples);
    Collections.sort(sorted);
    return sorted.get(sorted.size() / 2);
  }

  synchronized void clear() {
    marks.clear();
    down.clear();
  }

  synchronized String save() {
    StringBuilder out = new StringBuilder();
    marks.forEach(
        (k, m) -> out.append(m.ms).append(' ').append(m.at).append(' ').append(k).append('\n'));
    return out.toString();
  }

  synchronized void load(String saved) {
    for (String line : saved.split("\n")) {
      String[] part = line.split(" ", 3);
      if (part.length < 3) continue;
      try {
        marks.put(part[2], new Mark(Integer.parseInt(part[0]), Long.parseLong(part[1])));
      } catch (NumberFormatException ignored) {
        // A damaged line costs one measurement, the next scan restores it.
      }
    }
  }
}
