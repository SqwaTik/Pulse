package io.sqwatik.pulse;

import java.util.*;

/**
 * Run: javac -d out android/src/Auto.java android/test/AutoTest.java && java -cp out
 * io.sqwatik.pulse.AutoTest
 */
public final class AutoTest {
  static void eq(Object got, Object want, String what) {
    if (!Objects.equals(got, want))
      throw new AssertionError(what + ": " + got + ", expected " + want);
  }

  public static void main(String[] args) {
    long t = 1_000_000_000_000L;
    List<String> all = Arrays.asList("a", "b", "c", "d");
    Auto x = new Auto();
    eq(x.better(null, all, t), null, "nothing measured");
    x.put("a", 200, t);
    x.put("b", 100, t);
    x.put("c", -1, t);
    x.put("gone", 1, t);
    eq(x.order(all, t), Arrays.asList("b", "a"), "fastest first, dead and foreign skipped");
    eq(x.better(null, all, t), "b", "first pick");
    eq(x.better("b", all, t), null, "already on the best");
    eq(x.better("a", all, t), "b", "clear gain");
    x.put("a", 130, t);
    eq(x.better("a", all, t), null, "30 ms is not worth a reconnect");
    x.fail("b", t);
    eq(x.better("b", all, t), "a", "failover");
    eq(x.delay("b", t), -1, "shown as dead");
    x.fail("a", t);
    eq(x.better("a", all, t), null, "no live server");
    x.put("b", 90, t + 1);
    eq(x.better("a", all, t + 1), "b", "recovered");
    eq(x.order(all, t + Auto.FRESH + 2), Collections.emptyList(), "old measurements expire");
    eq(x.order(all, t - 5), Collections.emptyList(), "clock moved back");
    Auto y = new Auto();
    y.load(x.save() + "broken\nx y z\n");
    eq(y.order(all, t + 1), Arrays.asList("b"), "restored");
    eq(y.delay("a", t), 0, "unknown");
    eq(Auto.silent(1700, 312, 6), true, "accepts and stays silent");
    eq(Auto.silent(600, 0, 0), true, "no packets back");
    eq(Auto.silent(1700, 5400, 8), false, "answers");
    eq(Auto.silent(0, 0, 0), false, "idle");
    eq(Auto.silent(784, 292, 7), true, "short requests without answers");
    eq(Auto.silent(208, 208, 4), false, "keep-alive only");
    eq(Auto.median(Arrays.asList(900, 100, 120)), 120, "outlier ignored");
    eq(Auto.median(Arrays.asList(100, 300)), 300, "pessimistic for two");
    List<Long> times = Arrays.asList(300L, 200L, 250L, 400L, 900L);
    eq(Auto.patience(times.subList(0, 4), 3000), 3000, "too few answers to judge");
    eq(Auto.patience(times, 3000), 2000, "slowest answer and a resent packet");
    eq(Auto.patience(times, 5000), 3000, "a long timeout is respected");
    eq(Auto.patience(times, 1000), 1000, "never longer than the timeout");
    System.out.println("ok");
  }
}
