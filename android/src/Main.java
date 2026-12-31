package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.app.*;
import android.content.*;
import android.content.pm.*;
import android.net.*;
import android.os.*;
import android.view.*;
import android.widget.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import org.json.*;

/** The only activity: keeps the state and connects the screens with the tunnel. */
public final class Main extends Activity {
  final Handler handler = new Handler(Looper.getMainLooper());
  final ExecutorService io = Executors.newSingleThreadExecutor();
  SharedPreferences prefs;
  Stage stage;
  Home home;
  Servers servers;
  Settings settings;
  boolean loading;

  /** A manual check is queued or running. */
  boolean probing;

  private boolean startup, checking, resumed;
  private Future<?> download;
  private Stage.Layer list;
  private Stage.Sheet release;

  private final Runnable tick =
      new Runnable() {
        @Override
        public void run() {
          handler.removeCallbacks(this);
          home.update();
          servers.tick();
          if (!resumed) return;
          handler.postDelayed(this, Tunnel.active || probing || Finder.running() ? 200 : 1000);
        }
      };

  private final SharedPreferences.OnSharedPreferenceChangeListener releaseListener =
      (p, key) -> {
        if ("release".equals(key) && !isDestroyed()) renderBadge();
      };

  @Override
  public void onCreate(Bundle saved) {
    super.onCreate(saved);
    prefs = Profile.prefs(this);
    Ui.init(this);
    Finder.load(this);
    getWindow()
        .getDecorView()
        .setSystemUiVisibility(
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    // After the decor exists: creating it resets this flag from the theme.
    if (Build.VERSION.SDK_INT >= 29) getWindow().setNavigationBarContrastEnforced(false);
    stage = new Stage(this);
    settings = new Settings(this);
    servers = new Servers(this);
    home = new Home(this);
    home.attach(servers);
    stage.home(home);
    setContentView(stage);
    if (saved == null) home.enter();

    boolean update = Updates.OPEN.equals(getIntent().getAction());
    PackageInfo installed = Updates.installed(this);
    if (!prefs.contains("onboarded")
        && !prefs.contains("body")
        && !prefs.contains("mode")
        && installed.firstInstallTime == installed.lastUpdateTime) welcome();
    else {
      prefs.edit().putBoolean("onboarded", true).apply();
      Updates.schedule(this);
      if (saved == null && update) showRelease();
    }
    if (prefs.contains("body")) {
      startup = saved == null && !update;
      loadProfiles(profiles(), -1, false);
    }
  }

  @Override
  protected void onResume() {
    super.onResume();
    resumed = true;
    tick.run();
    prefs.registerOnSharedPreferenceChangeListener(releaseListener);
    renderBadge();
    if (grants != null) grants.run();
    else checkRelease(false);
    scanIfStale();
  }

  @Override
  protected void onPause() {
    resumed = false;
    handler.removeCallbacks(tick);
    prefs.unregisterOnSharedPreferenceChangeListener(releaseListener);
    super.onPause();
  }

  @Override
  protected void onDestroy() {
    handler.removeCallbacksAndMessages(null);
    if (download != null) download.cancel(true);
    if (probing) Finder.cancel();
    io.shutdown();
    super.onDestroy();
  }

  // Android 13 and later use the callback registered by the stage.
  @Override
  public void onBackPressed() {
    if (!stage.back()) super.onBackPressed();
  }

  @Override
  protected void onNewIntent(Intent intent) {
    super.onNewIntent(intent);
    if (Updates.OPEN.equals(intent.getAction())) showRelease();
  }

  @Override
  protected void onActivityResult(int request, int result, Intent data) {
    super.onActivityResult(request, result, data);
    if (request == 5 && grants != null) grants.run();
    if (request == 4
        && getPackageManager().canRequestPackageInstalls()
        && UpdateFile.file(this).isFile()) installRelease();
    if (request == 1 && result == RESULT_OK) connect();
  }

  @Override
  public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
    super.onRequestPermissionsResult(code, permissions, results);
    if (code != 3) return;
    if (grants != null) grants.run();
    Updates.notifyAvailable(this);
  }

  void note(String message) {
    stage.note(message);
  }

  /** Route and connection settings are read once, when the tunnel starts. */
  void changed() {
    if (Tunnel.active) home.hint("Изменения вступят в силу после переподключения");
  }

  // Connection

  void toggle() {
    if (Tunnel.active) {
      startService(new Intent(this, Tunnel.class).setAction(Tunnel.STOP));
      soon();
      return;
    }
    if (servers.size() == 0) {
      if (loading) note("Серверы загружаются");
      else subscription();
      return;
    }
    if ("Only".equals(prefs.getString("mode", "All"))
        && prefs.getStringSet("apps", Collections.emptySet()).isEmpty()) {
      note("Выберите хотя бы одно приложение");
      settings.open(1);
      return;
    }
    Intent request = VpnService.prepare(this);
    if (request != null) startActivityForResult(request, 1);
    else connect();
  }

  private void connect() {
    startForegroundService(new Intent(this, Tunnel.class));
    soon();
  }

  private void soon() {
    handler.removeCallbacks(tick);
    handler.postDelayed(tick, 50);
  }

  /** Chooses a server, or automatic mode with an empty key. */
  void select(String key) {
    prefs.edit().putString("selected", key).apply();
    if (Tunnel.active) startService(new Intent(this, Tunnel.class).setAction(Tunnel.SELECT));
    else if (key.isEmpty()) scanIfStale();
    tick.run();
    if (list != null) list.close();
  }

  // Servers

  int sortMode() {
    return prefs.getInt("sort", prefs.getBoolean("fast", false) ? 1 : 0);
  }

  void openServers() {
    if (servers.size() == 0) {
      subscription();
      return;
    }
    if (home.wide || list != null) return;
    if (servers.getParent() != null) ((ViewGroup) servers.getParent()).removeView(servers);
    LinearLayout page = column(this);
    add(page, stage.header("Серверы"), 56, 0);
    page.addView(servers, new LinearLayout.LayoutParams(-1, 0, 1));
    servers.rebuild(false);
    list =
        stage.page(
            page,
            () -> {
              list = null;
              servers.clearSearch();
            });
    servers.enter();
  }

  /** Starts a check of all servers, or stops the running one. */
  void probe() {
    if (Finder.running()) Finder.cancel();
    else if (!probing) scan(true);
  }

  /** Keeps the ranking fresh, so that automatic mode connects at once. */
  private void scanIfStale() {
    if (prefs.getString("selected", "").isEmpty()
        && !Tunnel.active
        && !probing
        && !Finder.running()
        && servers.size() > 0
        && System.currentTimeMillis() - Finder.lastFull > Auto.FULL) scan(false);
  }

  private void scan(boolean manual) {
    if (servers.size() == 0) return;
    probing = true;
    Context app = getApplicationContext();
    Finder.queue.execute(
        () -> {
          int alive = -1;
          boolean failed = false;
          try {
            JSONObject profile = Profile.parse(app, prefs.getString("body", ""));
            alive =
                Finder.scan(
                    app,
                    profile.getJSONObject("config").toString(),
                    Finder.keys(profile.getJSONArray("nodes")),
                    null,
                    null);
          } catch (Exception e) {
            failed = true;
            Journal.error(app, "Пинг", e);
          }
          int result = alive;
          boolean error = failed;
          runOnUiThread(
              () -> {
                probing = false;
                if (isDestroyed()) return;
                tick.run();
                if (result > 0 && Tunnel.active) Tunnel.reconsider();
                if (!manual) return;
                if (error) note("Не удалось запустить проверку");
                else if (result == 0) note("Ни один сервер не ответил. Проверьте сеть");
              });
        });
    tick.run();
  }

  // Subscriptions

  List<JSONObject> profiles() {
    List<JSONObject> items = new ArrayList<>();
    try {
      if (prefs.contains("body"))
        items.add(
            new JSONObject()
                .put("url", prefs.getString("url", ""))
                .put("body", prefs.getString("body", "")));
      JSONArray extra = new JSONArray(prefs.getString("extra", "[]"));
      for (int i = 0; i < extra.length(); i++) items.add(extra.getJSONObject(i));
    } catch (JSONException e) {
      throw new IllegalStateException(e);
    }
    return items;
  }

  void subscription() {
    List<JSONObject> all = profiles();
    if (all.isEmpty()) editSource(all, 0);
    else settings.open(3);
  }

  void refresh() {
    List<JSONObject> all = profiles();
    if (all.isEmpty()) subscription();
    else if (all.stream().noneMatch(r -> r.optString("url").startsWith("https://")))
      note("Ключи добавлены вручную");
    else loadProfiles(all, -2, true);
  }

  void editSource(List<JSONObject> all, int index) {
    Stage.Sheet s = stage.sheet(index < all.size() ? "Изменить источник" : "Новая подписка");
    s.text("HTTPS-ссылка подписки или ключ сервера");
    EditText url =
        s.field(
            "https://… или ключ", index < all.size() ? all.get(index).optString("url") : "", true);
    s.button("Отмена")
        .button(
            "Загрузить",
            1,
            () -> {
              String input = url.getText().toString().trim();
              if (input.isEmpty() || input.startsWith("http://")) {
                note("Укажите HTTPS-ссылку или ключ");
                return false;
              }
              for (int i = 0; i < all.size(); i++)
                if (i != index && input.equals(all.get(i).optString("url"))) {
                  note("Уже добавлено");
                  return false;
                }
              if (loading) {
                note("Подождите, идёт обновление");
                return false;
              }
              try {
                JSONObject item = new JSONObject().put("url", input);
                List<JSONObject> next = new ArrayList<>(all);
                if (index == next.size()) next.add(item);
                else next.set(index, item);
                loadProfiles(next, index, true);
                return true;
              } catch (JSONException e) {
                note("Неверная ссылка");
                return false;
              }
            })
        .show();
  }

  void deleteSource(List<JSONObject> all, int index, String name) {
    stage
        .sheet("Удалить источник?")
        .text(name + " и все его серверы исчезнут из списка.")
        .button("Отмена")
        .button(
            "Удалить",
            2,
            () -> {
              if (loading) {
                note("Подождите, идёт обновление");
                return false;
              }
              List<JSONObject> next = new ArrayList<>(all);
              next.remove(index);
              if (!next.isEmpty()) {
                loadProfiles(next, -1, true);
                return true;
              }
              if (Tunnel.active)
                startService(new Intent(this, Tunnel.class).setAction(Tunnel.STOP));
              Finder.cancel();
              Finder.auto.clear();
              Finder.lastFull = 0;
              SharedPreferences.Editor edit = prefs.edit();
              for (String key :
                  new String[] {
                    "url", "body", "extra", "selected", "stars", "prefer", "marks", "scanned"
                  }) edit.remove(key);
              edit.apply();
              servers.set(new JSONArray());
              settings.refresh();
              tick.run();
              return true;
            })
        .show();
  }

  /**
   * Parses the sources and shows their servers.
   *
   * @param target source to download, -1 for none, -2 for all while keeping cached copies
   */
  void loadProfiles(List<JSONObject> all, int target, boolean save) {
    if (loading) return;
    loading = true;
    settings.refresh();
    home.update();
    io.execute(
        () -> {
          try {
            JSONArray extra = new JSONArray();
            int failed = 0;
            for (int i = 0; i < all.size(); i++) {
              JSONObject r = all.get(i);
              String input = r.getString("url");
              if (i == target || (target == -2 && input.startsWith("https://"))) {
                try {
                  String data =
                      input.startsWith("https://")
                          ? new String(Profile.download(this, input, true), StandardCharsets.UTF_8)
                          : input;
                  Profile.parse(this, data, new JSONArray());
                  r.put("body", data);
                } catch (Exception e) {
                  if (target != -2 || !r.has("body")) throw e;
                  failed++;
                  Journal.error(this, "Подписка " + (i + 1) + " · сохранён кэш", e);
                }
              }
              if (i > 0) extra.put(r);
            }
            int stale = failed;
            String body = all.get(0).getString("body"), input = all.get(0).getString("url");
            JSONObject result = Profile.parse(this, body, extra);
            JSONArray nodes = result.getJSONArray("nodes");
            runOnUiThread(
                () -> {
                  loading = false;
                  if (isDestroyed()) return;
                  SharedPreferences.Editor edit = prefs.edit();
                  if (!Finder.keys(nodes).contains(prefs.getString("selected", "")))
                    edit.remove("selected");
                  if (save)
                    edit.putString("url", input)
                        .putString("body", body)
                        .putString("extra", extra.toString());
                  edit.apply();
                  servers.set(nodes);
                  settings.refresh();
                  tick.run();
                  if (save) {
                    Journal.add(this, "Подписка · серверов " + nodes.length());
                    changed();
                  }
                  int skipped = result.optInt("skipped");
                  if (skipped > 0) note("Пропущено XHTTP: " + skipped);
                  else if (save)
                    note(
                        stale > 0
                            ? "Не обновлено источников · " + stale
                            : "Серверов · " + nodes.length());
                  if (startup) {
                    if (!save
                        && prefs.getBoolean("refresh_start", false)
                        && all.stream().anyMatch(r -> r.optString("url").startsWith("https://"))) {
                      refresh();
                      return;
                    }
                    startup = false;
                    if (!Tunnel.active && prefs.getBoolean("connect_start", false)) {
                      toggle();
                      return;
                    }
                  }
                  scanIfStale();
                });
          } catch (Exception e) {
            Journal.error(this, "Подписка", e);
            runOnUiThread(
                () -> {
                  loading = false;
                  if (isDestroyed()) return;
                  settings.refresh();
                  tick.run();
                  note("Не удалось загрузить. Проверьте ссылку и сеть");
                  // A failed refresh leaves the saved servers usable.
                  if (startup
                      && servers.size() > 0
                      && !Tunnel.active
                      && prefs.getBoolean("connect_start", false)) toggle();
                  startup = false;
                });
          }
        });
  }

  // Permissions

  /** Updates the buttons of the permission page while it is open. */
  private Runnable grants;

  void welcome() {
    boolean first = !prefs.getBoolean("onboarded", false);
    LinearLayout page = column(this);
    page.setPadding(dp(24), dp(24), dp(24), dp(20));
    ImageView logo = new ImageView(this);
    logo.setImageBitmap(Ui.bitmap(R.drawable.logo));
    page.addView(logo, dp(40), dp(40));
    TextView heading = label(this, first ? "Первый запуск" : "Разрешения", 28, TEXT, bold);
    if (Build.VERSION.SDK_INT >= 28) heading.setAccessibilityHeading(true);
    heading.setPadding(0, dp(24), 0, dp(8));
    page.addView(heading);
    page.addView(paragraph("Разрешения можно выдать сейчас или позже в настройках."));

    page.addView(caption("УВЕДОМЛЕНИЯ"));
    page.addView(
        paragraph(
            "Статус подключения и новые версии Pulse. Без уведомлений обновления видны в"
                + " приложении."));
    Widgets.Pill notifications =
        new Widgets.Pill(
            this,
            0,
            "",
            () -> {
              if (getSystemService(NotificationManager.class).areNotificationsEnabled()) return;
              if (Build.VERSION.SDK_INT >= 33 && !prefs.getBoolean("asked", false))
                askNotifications();
              else notificationSettings();
            });
    add(page, notifications, 50, 14);

    page.addView(caption("VPN"));
    page.addView(
        paragraph(
            "Android запросит согласие на создание туннеля. Выдача разрешения может отключить"
                + " другой VPN. Pulse подключится по вашей команде."));
    Widgets.Pill vpn =
        new Widgets.Pill(
            this,
            0,
            "",
            () -> {
              Intent request = VpnService.prepare(this);
              if (request != null) startActivityForResult(request, 5);
            });
    add(page, vpn, 50, 14);
    if ((Build.VERSION.SDK_INT >= 28
            && getSystemService(ActivityManager.class).isBackgroundRestricted())
        || getSystemService(ConnectivityManager.class).getRestrictBackgroundStatus()
            == ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED)
      add(
          page,
          new Widgets.Pill(
              this, 0, "Проверить ограничения в фоне", () -> appInfo(getPackageName())),
          50,
          14);
    page.addView(new Space(this), new LinearLayout.LayoutParams(-1, 0, 1));
    Widgets.Pill next = new Widgets.Pill(this, 0, first ? "Продолжить" : "Готово", stage::back);
    next.primary();
    add(page, next, 54, 28);

    grants =
        () -> {
          boolean on = getSystemService(NotificationManager.class).areNotificationsEnabled();
          grant(notifications, on, "Уведомления включены", "Разрешить уведомления");
          grant(vpn, VpnService.prepare(this) == null, "VPN разрешён", "Разрешить VPN");
        };
    grants.run();
    ScrollView scroll = new ScrollView(this);
    scroll.setFillViewport(true);
    scroll.addView(page);
    stage.page(
        scroll,
        () -> {
          grants = null;
          prefs.edit().putBoolean("onboarded", true).apply();
          Updates.schedule(this);
          checkRelease(false);
        });
  }

  private static void grant(Widgets.Pill button, boolean on, String yes, String no) {
    button.ink = on ? GREEN : TEXT;
    button.set(on ? "✓   " + yes : no);
  }

  private TextView caption(String value) {
    TextView v = label(this, value, 12, GREEN, semi);
    v.setPadding(0, dp(28), 0, dp(8));
    return v;
  }

  private TextView paragraph(String value) {
    TextView v = label(this, value, 14.5f, MUTED, regular);
    v.setLineSpacing(dp(3), 1);
    return v;
  }

  void askNotifications() {
    if (Build.VERSION.SDK_INT >= 33
        && checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED) {
      prefs.edit().putBoolean("asked", true).apply();
      requestPermissions(new String[] {android.Manifest.permission.POST_NOTIFICATIONS}, 3);
    }
  }

  void notificationSettings() {
    startActivity(
        new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName()));
  }

  void appInfo(String pkg) {
    try {
      startActivity(
          new Intent(
              android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
              Uri.parse("package:" + pkg)));
    } catch (Exception e) {
      note("Настройки приложения недоступны");
    }
  }

  // Updates

  String version() {
    return Updates.installed(this).versionName;
  }

  private void renderBadge() {
    JSONObject r = Updates.available(this);
    home.badge(r == null ? null : Updates.label(r));
  }

  void checkRelease(boolean manual) {
    if (!manual && (checking || !prefs.getBoolean("auto_update", true))) return;
    checking = true;
    if (manual) note("Проверяю стабильный выпуск…");
    Updates.queue.execute(
        () -> {
          try {
            Updates.check(getApplicationContext(), manual);
            runOnUiThread(
                () -> {
                  checking = false;
                  if (isDestroyed()) return;
                  renderBadge();
                  if (manual) showRelease();
                });
          } catch (Exception e) {
            Journal.error(this, "Версия", e);
            runOnUiThread(
                () -> {
                  checking = false;
                  if (manual && !isDestroyed())
                    stage
                        .sheet("Не удалось проверить версию")
                        .text("Проверьте сеть или откройте страницу выпусков.")
                        .button("Закрыть")
                        .button(
                            "Открыть GitHub",
                            1,
                            () -> {
                              openWeb(Updates.WEB + "latest");
                              return true;
                            })
                        .show();
                });
          }
        });
  }

  void showRelease() {
    JSONObject r = Updates.available(this);
    if (r == null) {
      note("Установлена актуальная версия");
      return;
    }
    if (release != null && release.showing()) return;
    release =
        stage
            .sheet("Pulse " + Updates.label(r))
            .text(
                r.optString("notes")
                    .split("## Windows", 2)[0]
                    .replace("## Android", "")
                    .replaceAll("(?m)^Android build: [0-9]+", "")
                    .trim())
            .button("Позже")
            .button(
                "Скачать · " + (r.optLong("size") / 1048576) + " МБ",
                1,
                () -> {
                  downloadRelease(r);
                  return true;
                })
            .show();
  }

  private void downloadRelease(JSONObject r) {
    Widgets.Pill bar = new Widgets.Pill(this, 0, "0%", () -> {});
    bar.setClickable(false);
    bar.progress(0);
    Stage.Sheet sheet =
        stage
            .sheet("Загрузка Pulse")
            .view(bar, 48)
            .button("Отмена")
            .onClose(
                () -> {
                  if (download != null) download.cancel(true);
                })
            .show()
            .lock();
    release = sheet;
    download =
        Updates.queue.submit(
            () -> {
              try {
                UpdateFile.download(
                    this,
                    r,
                    n ->
                        runOnUiThread(
                            () -> {
                              bar.progress(n / 100f);
                              bar.set(n == 100 ? "Проверка подписи…" : n + "%");
                            }));
                runOnUiThread(
                    () -> {
                      if (isDestroyed() || !sheet.showing()) return;
                      sheet.close();
                      release =
                          stage
                              .sheet("Pulse " + Updates.label(r))
                              .text(
                                  "Подпись и SHA-256 проверены. Установка прервёт активное"
                                      + " VPN-соединение.")
                              .button("Позже")
                              .button(
                                  "Установить",
                                  1,
                                  () -> {
                                    installRelease();
                                    return true;
                                  })
                              .show();
                    });
              } catch (Exception e) {
                Journal.error(this, "Загрузка APK", e);
                runOnUiThread(
                    () -> {
                      if (isDestroyed() || !sheet.showing()) return;
                      sheet.close();
                      note(
                          e instanceof SecurityException
                              ? "Проверка APK не пройдена"
                              : "Не удалось загрузить обновление");
                    });
              }
            });
  }

  private void installRelease() {
    try {
      if (!getPackageManager().canRequestPackageInstalls()) {
        startActivityForResult(
            new Intent(
                android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:" + getPackageName())),
            4);
        return;
      }
      startActivity(
          new Intent(Intent.ACTION_VIEW)
              .setDataAndType(UpdateFile.URI, UpdateFile.MIME)
              .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION));
    } catch (Exception e) {
      Journal.error(this, "Установка", e);
      note("Системный установщик недоступен");
    }
  }

  private void openWeb(String url) {
    try {
      startActivity(new Intent(Intent.ACTION_VIEW, Uri.parse(url)));
    } catch (ActivityNotFoundException e) {
      note("Нет браузера");
    }
  }
}
