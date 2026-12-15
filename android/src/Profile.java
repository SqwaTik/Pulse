package io.sqwatik.pulse;

import android.content.*;
import android.provider.Settings;
import java.io.*;
import java.net.*;
import java.nio.charset.StandardCharsets;
import java.nio.file.*;
import java.util.*;
import org.json.*;

final class Profile {
  static SharedPreferences prefs(Context context) {
    return context.getSharedPreferences("pulse", Context.MODE_PRIVATE);
  }

  static byte[] read(InputStream input, int limit) throws IOException {
    try (InputStream in = input;
        ByteArrayOutputStream data = new ByteArrayOutputStream()) {
      byte[] buf = new byte[16384];
      for (int n; (n = in.read(buf)) != -1; ) {
        if (data.size() + n > limit) throw new IOException("Response too large");
        data.write(buf, 0, n);
      }
      return data.toByteArray();
    }
  }

  static byte[] download(Context ctx, String address, boolean subscription) throws Exception {
    URL url = new URL(address);
    if (!"https".equals(url.getProtocol())) throw new IOException();
    HttpURLConnection conn = (HttpURLConnection) url.openConnection();
    conn.setConnectTimeout(10000);
    conn.setReadTimeout(15000);
    conn.setRequestProperty("User-Agent", "sing-box/1.13");
    if (subscription) {
      conn.setRequestProperty("x-device-os", "Android");
      conn.setRequestProperty(
          "x-hwid",
          Settings.Secure.getString(ctx.getContentResolver(), Settings.Secure.ANDROID_ID));
    }
    try {
      int code = conn.getResponseCode();
      if (code >= 400)
        Journal.add(ctx, (subscription ? "Подписка" : "Загрузка") + " · HTTP " + code);
      return read(conn.getInputStream(), subscription ? 2097152 : 16777216);
    } finally {
      conn.disconnect();
    }
  }

  static void rules(Context ctx, String id, String path) throws Exception {
    File file = new File(ctx.getFilesDir(), id + ".srs");
    if (file.exists() && System.currentTimeMillis() - file.lastModified() < 604800000L) return;
    try {
      byte[] bytes =
          download(ctx, "https://raw.githubusercontent.com/SagerNet/" + path + ".srs", false);
      if (bytes.length < 4 || bytes[0] != 'S' || bytes[1] != 'R' || bytes[2] != 'S')
        throw new IOException();
      Path tmp = Files.write(new File(ctx.getFilesDir(), id + ".tmp").toPath(), bytes);
      Files.move(tmp, file.toPath(), StandardCopyOption.REPLACE_EXISTING);
    } catch (IOException e) {
      Journal.error(ctx, id, e);
      if (!file.exists()) throw e;
    }
  }

  static JSONObject current(Context ctx) throws Exception {
    SharedPreferences p = prefs(ctx);
    if (p.getBoolean("ru_direct", false)) {
      rules(ctx, "geoip-ru", "sing-geoip/rule-set/geoip-ru");
      rules(ctx, "geosite-ru", "sing-geosite/rule-set/geosite-category-ru");
    }
    if (p.getBoolean("block_ads", false))
      rules(ctx, "geosite-ads", "sing-geosite/rule-set/geosite-category-ads-all");
    JSONObject result = parse(ctx, p.getString("body", ""));
    if ("Only".equals(p.getString("mode", "All"))
        && !result
            .getJSONObject("config")
            .getJSONArray("inbounds")
            .getJSONObject(0)
            .has("include_package")) {
      throw new IOException("Empty allowlist");
    }
    return result;
  }

  static JSONObject parse(Context ctx, String body) throws Exception {
    return parse(ctx, body, new JSONArray(prefs(ctx).getString("extra", "[]")));
  }

  static JSONObject parse(Context ctx, String body, JSONArray extra) throws Exception {
    SharedPreferences p = prefs(ctx);
    JSONArray bodies = new JSONArray();
    for (int i = 0; i < extra.length(); i++) bodies.put(extra.getJSONObject(i).getString("body"));
    JSONObject settings =
        new JSONObject()
            .put("selected", p.getString("selected", ""))
            .put("apps_mode", p.getString("mode", "All"))
            .put("apps", new JSONArray(p.getStringSet("apps", Collections.emptySet())))
            .put("ipv6", p.getBoolean("ipv6", false))
            .put("tcp_fast_open", p.getBoolean("tcp_fast_open", false))
            .put("mtu", p.getInt("mtu", 1500))
            .put("dns", p.getString("dns", "cloudflare"))
            .put("ru_direct", p.getBoolean("ru_direct", false))
            .put("block_ads", p.getBoolean("block_ads", false))
            .put("bypass_lan", p.getBoolean("bypass_lan", true));
    JSONObject request =
        new JSONObject()
            .put("prefer", new JSONArray(p.getString("prefer", "[]")))
            .put("extra", bodies)
            .put("body", body)
            .put("settings", settings)
            .put("rules_dir", ctx.getFilesDir().toString());
    Process proc =
        new ProcessBuilder(ctx.getApplicationInfo().nativeLibraryDir + "/libpulse.so").start();
    try {
      try (OutputStream stdin = proc.getOutputStream()) {
        stdin.write(request.toString().getBytes(StandardCharsets.UTF_8));
      }
      byte[] data = read(proc.getInputStream(), 16777216);
      if (proc.waitFor() != 0) throw new IOException("Unsupported subscription");
      return new JSONObject(new String(data, StandardCharsets.UTF_8));
    } finally {
      proc.destroy();
    }
  }
}
