package io.sqwatik.pulse;

import android.content.Context;
import java.util.*;

final class Journal {
  static synchronized void add(Context c, String event) {
    String line = String.format(Locale.ROOT, "%1$td.%1$tm %1$tT  %2$s\n", new Date(), event);
    String all = line + read(c);
    int end = all.lastIndexOf('\n', Math.min(24000, all.length()));
    Profile.prefs(c).edit().putString("journal", all.substring(0, end + 1)).apply();
  }

  static String read(Context c) {
    return Profile.prefs(c).getString("journal", "");
  }

  static void error(Context c, String stage, Throwable e) {
    String msg = String.valueOf(e.getMessage()).toLowerCase(Locale.ROOT);
    String reason = e.getClass().getSimpleName();
    for (String category :
        new String[] {
          "timeout",
          "deadline",
          "refused",
          "unreachable",
          "reset",
          "certificate",
          "tls",
          "dns",
          "lookup",
          "eof",
          "permission",
          "empty allowlist",
          "unsupported subscription",
          "broken pipe",
          "no route",
          "inactive",
          "selector"
        }) {
      if (msg.contains(category)) {
        reason += " · " + category;
        break;
      }
    }
    add(c, stage + " · " + reason);
  }
}
