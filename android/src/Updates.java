package io.sqwatik.pulse;

import android.app.*;
import android.app.job.*;
import android.content.*;
import android.content.pm.*;
import android.os.*;
import java.nio.charset.StandardCharsets;
import java.util.concurrent.*;
import java.util.regex.*;
import org.json.*;

public final class Updates extends JobService {
  static final int ID = 2021;
  static final long PERIOD = 30 * 60 * 1000L;
  static final String WEB = "https://github.com/SqwaTik/Pulse/releases/";
  static final ExecutorService queue = Executors.newSingleThreadExecutor();
  static final String OPEN = "io.sqwatik.pulse.UPDATE";
  Future<?> task;

  static void schedule(Context c) {
    JobScheduler scheduler = c.getSystemService(JobScheduler.class);
    if (!Profile.prefs(c).getBoolean("auto_update", true)) {
      scheduler.cancel(ID);
      c.getSystemService(NotificationManager.class).cancel(ID);
      return;
    }
    if (scheduler.getPendingJob(ID) == null) {
      int result =
          scheduler.schedule(
              new JobInfo.Builder(ID, new ComponentName(c, Updates.class))
                  .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                  .setPeriodic(PERIOD)
                  .setPersisted(true)
                  .build());
      if (result != JobScheduler.RESULT_SUCCESS)
        Journal.add(c, "Не удалось назначить проверку обновлений");
    }
  }

  public boolean onStartJob(JobParameters params) {
    task =
        queue.submit(
            () -> {
              boolean retry = false;
              try {
                check(this, false);
              } catch (Exception e) {
                Journal.error(this, "Автообновление", e);
                retry = true;
              }
              if (!Thread.currentThread().isInterrupted()) jobFinished(params, retry);
            });
    return true;
  }

  public boolean onStopJob(JobParameters params) {
    if (task != null) task.cancel(true);
    return true;
  }

  static PackageInfo installed(Context c) {
    try {
      return c.getPackageManager().getPackageInfo(c.getPackageName(), 0);
    } catch (PackageManager.NameNotFoundException e) {
      throw new IllegalStateException(e);
    }
  }

  static boolean newer(String tag, int code, String local, int build) {
    if (!tag.matches("v[0-9]+[.][0-9]+[.][0-9]+")) throw new IllegalArgumentException();
    String[] remote = tag.substring(1).split("[.]"), here = local.split("[.]");
    for (int i = 0; i < 3; i++) {
      int cmp = Integer.compare(Integer.parseInt(remote[i]), Integer.parseInt(here[i]));
      if (cmp != 0) return cmp > 0;
    }
    return code > build;
  }

  static JSONObject available(Context c) {
    try {
      JSONObject r = new JSONObject(Profile.prefs(c).getString("release", "{}"));
      if (!r.has("tag")) return null;
      PackageInfo info = installed(c);
      if (newer(r.optString("tag"), r.optInt("code"), info.versionName, info.versionCode)) return r;
    } catch (Exception ignored) {
    }
    return null;
  }

  static void check(Context c, boolean manual) throws Exception {
    SharedPreferences p = Profile.prefs(c);
    if (!manual && !p.getBoolean("auto_update", true)) return;
    long elapsed = System.currentTimeMillis() - p.getLong("checked", 0);
    if (manual || elapsed < 0 || elapsed >= PERIOD - 60000) {
      JSONObject api =
          new JSONObject(
              new String(
                  Profile.download(
                      c, "https://api.github.com/repos/SqwaTik/Pulse/releases/latest", false),
                  StandardCharsets.UTF_8));
      String tag = api.getString("tag_name"), body = api.optString("body");
      if (api.optBoolean("prerelease") || api.optBoolean("draft")) throw new java.io.IOException();
      Matcher m = Pattern.compile("(?m)^Android build: ([0-9]+)\\s*$").matcher(body);
      int code = m.find() ? Integer.parseInt(m.group(1)) : 0;
      JSONArray assets = api.getJSONArray("assets");
      JSONObject apk = null;
      for (int i = 0; i < assets.length(); i++)
        if ("Pulse.apk".equals(assets.getJSONObject(i).optString("name")))
          apk = assets.getJSONObject(i);
      if (apk == null || !apk.optString("digest").matches("sha256:[a-f0-9]{64}"))
        throw new java.io.IOException();
      PackageInfo info = installed(c);
      boolean update = newer(tag, code, info.versionName, info.versionCode);
      JSONObject record =
          new JSONObject()
              .put("tag", tag)
              .put("code", code)
              .put("hash", apk.getString("digest"))
              .put("size", apk.getLong("size"))
              .put("notes", body.substring(0, Math.min(body.length(), 3000)));
      p.edit()
          .putString("release", update ? record.toString() : "{}")
          .putLong("checked", System.currentTimeMillis())
          .apply();
      Journal.add(c, "Проверка Pulse · " + tag + " · " + code);
    }
    notifyAvailable(c);
  }

  static void notifyAvailable(Context c) {
    SharedPreferences p = Profile.prefs(c);
    NotificationManager nm = c.getSystemService(NotificationManager.class);
    JSONObject r = available(c);
    if (r == null || !p.getBoolean("auto_update", true)) {
      nm.cancel(ID);
      return;
    }
    nm.createNotificationChannel(
        new NotificationChannel(
            "updates", "Обновления Pulse", NotificationManager.IMPORTANCE_DEFAULT));
    if (!nm.areNotificationsEnabled()
        || nm.getNotificationChannel("updates").getImportance() == 0
        || r.optString("hash").equals(p.getString("notified", ""))) return;
    Intent open =
        new Intent(c, Main.class)
            .setAction(OPEN)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP | Intent.FLAG_ACTIVITY_CLEAR_TOP);
    nm.notify(
        ID,
        new Notification.Builder(c, "updates")
            .setSmallIcon(R.drawable.status_pulse)
            .setContentTitle("Доступна новая версия Pulse")
            .setContentText(label(r) + " · Посмотреть изменения")
            .setContentIntent(
                PendingIntent.getActivity(
                    c, ID, open, PendingIntent.FLAG_IMMUTABLE | PendingIntent.FLAG_UPDATE_CURRENT))
            .setAutoCancel(true)
            .build());
    p.edit().putString("notified", r.optString("hash")).apply();
  }

  static String label(JSONObject r) {
    return r.optString("tag") + (r.optInt("code") > 0 ? " · сборка " + r.optInt("code") : "");
  }
}
