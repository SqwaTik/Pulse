package io.sqwatik.pulse;

import android.app.*;
import android.content.*;
import android.content.pm.*;
import android.graphics.*;
import android.graphics.drawable.GradientDrawable;
import android.net.VpnService;
import android.os.*;
import android.text.*;
import android.view.*;
import android.widget.*;
import io.nekohasekai.libbox.Libbox;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.concurrent.*;
import org.json.*;

public final class Main extends Activity {
  static final int BG = 0xff0a0a0c,
      PANEL = 0xff141418,
      TEXT = 0xfff4f4f5,
      MUTED = 0xff9999a4,
      GREEN = 0xff34d399;
  final Handler handler = new Handler(Looper.getMainLooper());
  final ExecutorService io = Executors.newSingleThreadExecutor();

  final Map<String, String> times = new HashMap<>();
  SharedPreferences prefs;
  LinearLayout root;
  Button connect, ping;
  TextView state, title;
  ListView list;
  JSONArray nodes = new JSONArray();
  volatile int generation;
  int remaining;
  boolean loading;
  final String[] modes = {"All", "Exclude", "Only"};
  final String[] labels = {"Все через VPN", "Кроме выбранных", "Только выбранные"};

  int dp(int n) {
    return Math.round(n * getResources().getDisplayMetrics().density);
  }

  GradientDrawable background(int color) {
    GradientDrawable bg = new GradientDrawable();
    bg.setColor(color);
    bg.setCornerRadius(dp(12));
    if (color != LIGHT) bg.setStroke(dp(1), BORDER);
    return bg;
  }

  TextView text(String value, int size, int color) {
    TextView v = new TextView(this);
    v.setText(value);
    v.setTextSize(size);
    v.setTextColor(color);
    v.setGravity(Gravity.CENTER_VERTICAL);
    return v;
  }

  Button button(String value, Runnable onClick) {
    Button b = new Button(this);
    b.setAllCaps(false);
    b.setText(value);
    b.setTextSize(14);
    b.setTextColor(TEXT);
    b.setBackground(background(PANEL));
    b.setOnTouchListener(
        (v, e) -> {
          boolean down = e.getActionMasked() == MotionEvent.ACTION_DOWN;
          if (down
              || e.getActionMasked() == MotionEvent.ACTION_UP
              || e.getActionMasked() == MotionEvent.ACTION_CANCEL)
            v.animate()
                .scaleX(down ? .966f : 1f)
                .scaleY(down ? .966f : 1f)
                .setDuration(down ? 90 : 180)
                .start();
          return false;
        });
    b.setOnClickListener(v -> onClick.run());
    return b;
  }

  void add(LinearLayout parent, View v, int height, int margin) {
    LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(-1, dp(height));
    lp.topMargin = dp(margin);
    parent.addView(v, lp);
  }

  void note(String message) {
    Toast.makeText(this, message, Toast.LENGTH_SHORT).show();
  }

  void changed() {
    update();
    if (Tunnel.active) notice.setText("Изменения вступят в силу после переподключения");
  }

  TextView serverName, metadata, down, up, subTitle, notice;
  LinearLayout home;
  long lastTime, lastRx, lastTx;
  String lastStatus = "", lastActual = "";
  final List<Integer> shownNodes = new ArrayList<>();
  final Map<String, List<Integer>> byCountry = new LinkedHashMap<>();
  final Set<String> expanded = new HashSet<>();
  String query = "";
  final int LIGHT = 0xffededef, BORDER = 0xff2a2a31;

  android.graphics.drawable.Drawable icon(int id, int size, int color) {
    android.graphics.drawable.Drawable d = getDrawable(id).mutate();
    d.setBounds(0, 0, dp(size), dp(size));
    d.setTint(color);
    return d;
  }

  void leading(TextView v, int id, int size, int color) {
    v.setCompoundDrawables(icon(id, size, color), null, null, null);
    v.setCompoundDrawablePadding(dp(9));
  }

  LinearLayout column() {
    LinearLayout l = new LinearLayout(this);
    l.setOrientation(LinearLayout.VERTICAL);
    return l;
  }

  void tile(LinearLayout row, boolean receive) {
    LinearLayout box = column();
    box.setPadding(dp(16), dp(10), dp(12), dp(10));
    box.setBackground(background(PANEL));
    TextView caption = text(receive ? "Загрузка" : "Отдача", 13, MUTED);
    leading(caption, receive ? R.drawable.down : R.drawable.up, 16, MUTED);
    add(box, caption, 22, 0);
    TextView value = text("0 КБ/с", 19, MUTED);
    value.setTypeface(Typeface.create("sans-serif-medium", 0));
    if (receive) down = value;
    else up = value;
    add(box, value, 30, 3);
    row.addView(box, new LinearLayout.LayoutParams(0, -1, 1));
  }

  String speed(long delta, long millis) {
    double rate = Math.max(0, delta) * 1000.0 / Math.max(1, millis) / 1024;
    return rate >= 1024
        ? String.format(Locale.getDefault(), "%.1f МБ/с", rate / 1024)
        : Math.round(rate) + " КБ/с";
  }

  void update() {
    long now = SystemClock.elapsedRealtime();
    boolean live = Tunnel.since != 0;
    boolean busy = Tunnel.active;
    long seconds = live ? (now - Tunnel.since) / 1000 : 0;
    String status = Tunnel.status;
    if (!lastActual.equals(Tunnel.actual)) {
      lastActual = Tunnel.actual;
      summary();
    }
    String label =
        live
            ? String.format(
                Locale.ROOT,
                "ЗАЩИЩЕНО   ·   %02d:%02d:%02d",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60)
            : busy ? status : status.startsWith("Ошибка") ? "ОШИБКА" : "НЕ ПОДКЛЮЧЕНО";
    state.setText("●   " + label);
    if (!status.equals(lastStatus)) {
      lastStatus = status;
      state.setTextColor(
          live ? GREEN : busy ? 0xfffbbf24 : status.startsWith("Ошибка") ? 0xfff87171 : MUTED);
      notice.setText(status.startsWith("Ошибка") ? status : "");
      int ink = busy ? TEXT : BG;
      connect.setText(live ? "Отключить" : busy ? "Отменить" : "Подключить");
      connect.setTextColor(ink);
      leading(connect, R.drawable.power, 20, ink);
      connect.setBackground(background(busy ? 0xff1b1b20 : LIGHT));
      connect.setAlpha(.7f);
      connect.animate().alpha(1).setDuration(180).start();
      enter(state);
      enter(serverName);
      updateBackground(live);
    }
    long rx = android.net.TrafficStats.getUidRxBytes(android.os.Process.myUid());
    long tx = android.net.TrafficStats.getUidTxBytes(android.os.Process.myUid());
    if (lastTime == 0 || now - lastTime >= 900 || !live) {
      down.setText(speed(live && lastTime != 0 ? rx - lastRx : 0, now - lastTime));
      up.setText(speed(live && lastTime != 0 ? tx - lastTx : 0, now - lastTime));
      down.setTextColor(live ? TEXT : MUTED);
      up.setTextColor(live ? TEXT : MUTED);
      lastTime = now;
      lastRx = rx;
      lastTx = tx;
    }
  }

  void updateBackground(boolean live) {
    Bitmap bitmap = BitmapFactory.decodeResource(getResources(), R.drawable.pattern);
    bitmap.setDensity(480);
    android.graphics.drawable.BitmapDrawable wallpaper =
        new android.graphics.drawable.BitmapDrawable(getResources(), bitmap);
    wallpaper.setTileModeXY(Shader.TileMode.REPEAT, Shader.TileMode.REPEAT);
    wallpaper.setAlpha(11);
    GradientDrawable light =
        new GradientDrawable(
            GradientDrawable.Orientation.TOP_BOTTOM,
            new int[] {live ? 0x2134d399 : 0x0bffffff, 0x00000000});
    light.setGradientType(GradientDrawable.RADIAL_GRADIENT);
    light.setGradientCenter(.5f, .39f);
    light.setGradientRadius(dp(340));
    android.graphics.drawable.Drawable glow = light;
    if (lastGlow != null) {
      android.graphics.drawable.TransitionDrawable fade =
          new android.graphics.drawable.TransitionDrawable(
              new android.graphics.drawable.Drawable[] {lastGlow, light});
      fade.setCrossFadeEnabled(true);
      glow = fade;
    }
    lastGlow = light;
    root.setBackground(
        new android.graphics.drawable.LayerDrawable(
            new android.graphics.drawable.Drawable[] {
              new android.graphics.drawable.ColorDrawable(BG), wallpaper, glow
            }));
    if (glow instanceof android.graphics.drawable.TransitionDrawable)
      ((android.graphics.drawable.TransitionDrawable) glow).startTransition(420);
  }

  GradientDrawable lastGlow;

  void summary() {
    String selected = prefs.getString("selected", "");
    JSONObject current = null;
    for (int i = 0; i < nodes.length(); i++) {
      JSONObject node = nodes.optJSONObject(i);
      if (node.optString("key").equals(selected)) {
        current = node;
        break;
      }
    }
    boolean empty = nodes.length() == 0;
    serverName.setText(
        empty
            ? "Нет серверов"
            : current == null ? "Самый быстрый" : flag(current) + current.optString("name"));
    serverName.setCompoundDrawables(
        current == null ? icon(empty ? R.drawable.globe : R.drawable.zap, 28, TEXT) : null,
        null,
        icon(R.drawable.chevron, 20, MUTED),
        null);
    serverName.setCompoundDrawablePadding(dp(10));
    metadata.setText(
        empty
            ? "Добавьте подписку или ключ сервера"
            : current == null
                ? "Авто   ·   " + (Tunnel.actual.isEmpty() ? "TUN" : Tunnel.actual)
                : current.optString("proto")
                    + "   ·   TUN"
                    + (times.containsKey(selected) ? "   ·   " + times.get(selected) : ""));
    subTitle.setText(loading ? "Обновление…" : empty ? "Добавить подписку" : "Подписка");
    title.setText(
        empty ? "Ссылка подписки или ключ" : "Серверов в профиле   ·   " + nodes.length());
  }

  String flag(JSONObject n) {
    String code = n.optString("country").toUpperCase(Locale.ROOT);
    if (!code.matches("[A-Z]{2}")) return "";
    return new String(Character.toChars(127397 + code.charAt(0)))
        + new String(Character.toChars(127397 + code.charAt(1)))
        + "  ";
  }

  final Runnable tick =
      new Runnable() {
        public void run() {
          update();
          handler.postDelayed(this, 500);
        }
      };

  @Override
  protected void onResume() {
    super.onResume();
    tick.run();
    prefs.registerOnSharedPreferenceChangeListener(releaseListener);
    renderBadge();
    if (setupDialog != null) permissionStatus();
    else checkRelease(false);
  }

  @Override
  protected void onPause() {
    handler.removeCallbacks(tick);
    prefs.unregisterOnSharedPreferenceChangeListener(releaseListener);
    super.onPause();
  }

  @Override
  protected void onDestroy() {
    generation++;
    if (download != null) download.cancel(true);
    io.shutdown();
    super.onDestroy();
  }

  void gap(float weight) {
    home.addView(new Space(this), new LinearLayout.LayoutParams(-1, 0, weight));
  }

  @Override
  public void onCreate(Bundle saved) {
    super.onCreate(saved);
    prefs = Profile.prefs(this);
    root = column();
    root.setOnApplyWindowInsetsListener(
        (v, i) -> {
          int side = Math.max(dp(20), (v.getWidth() - dp(440)) / 2);
          v.setPadding(
              side + i.getSystemWindowInsetLeft(), i.getSystemWindowInsetTop(),
              side + i.getSystemWindowInsetRight(), i.getSystemWindowInsetBottom());
          return i;
        });
    getWindow()
        .getDecorView()
        .setSystemUiVisibility(
            View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    setContentView(root);
    LinearLayout bar = new LinearLayout(this);
    bar.setGravity(Gravity.CENTER_VERTICAL);
    TextView logo = text("  pulse", 19, TEXT);
    logo.setTypeface(Typeface.DEFAULT_BOLD);
    android.graphics.drawable.Drawable mark = getDrawable(R.drawable.pulse);
    mark.setBounds(0, 0, dp(26), dp(26));
    logo.setCompoundDrawables(mark, null, null, null);
    bar.addView(logo, new LinearLayout.LayoutParams(0, -1, 1));
    updateBadge = button("Обновить", this::showRelease);
    updateBadge.setTextColor(GREEN);
    updateBadge.setVisibility(View.GONE);
    bar.addView(updateBadge, dp(110), dp(44));
    ImageButton gear = new ImageButton(this);
    gear.setImageResource(R.drawable.settings);
    gear.setScaleType(ImageView.ScaleType.FIT_CENTER);
    gear.setPadding(dp(12), dp(12), dp(12), dp(12));
    gear.setBackgroundColor(Color.TRANSPARENT);
    gear.setContentDescription("Настройки");
    gear.setOnClickListener(v -> settings());
    bar.addView(gear, dp(48), dp(48));
    add(root, bar, 56, 4);
    ScrollView scroll = new ScrollView(this);
    scroll.setFillViewport(true);
    home = column();
    scroll.addView(home);
    root.addView(scroll, new LinearLayout.LayoutParams(-1, 0, 1));
    gap(.85f);
    state = text("", 12, MUTED);
    state.setLetterSpacing(.08f);
    state.setTypeface(Typeface.create("sans-serif-medium", 0));
    add(home, state, 24, 16);
    serverName = text("", 28, TEXT);
    serverName.setTypeface(Typeface.DEFAULT_BOLD);
    serverName.setSingleLine();
    serverName.setEllipsize(TextUtils.TruncateAt.END);
    serverName.setOnClickListener(v -> choose());
    add(home, serverName, 48, 5);
    metadata = text("", 14, MUTED);
    add(home, metadata, 24, 1);
    connect = button("", this::toggle);
    connect.setTextSize(16);
    connect.setTypeface(Typeface.create("sans-serif-medium", 0));
    connect.addOnLayoutChangeListener((v, l, t, r, b, ol, ot, or, ob) -> centerPower());
    add(home, connect, 56, 24);
    LinearLayout stats = new LinearLayout(this);
    tile(stats, true);
    stats.addView(new Space(this), dp(12), 1);
    tile(stats, false);
    add(home, stats, 76, 14);
    Button browse = button("Серверы", this::choose);
    leading(browse, R.drawable.globe, 19, TEXT);
    browse.setGravity(Gravity.CENTER_VERTICAL);
    browse.setPadding(dp(16), 0, dp(16), 0);
    browse.setCompoundDrawables(
        icon(R.drawable.globe, 19, TEXT), null, icon(R.drawable.chevron, 18, MUTED), null);
    add(home, browse, 52, 14);
    notice = text("", 13, 0xfffbbf24);
    add(home, notice, 44, 3);
    gap(1);
    LinearLayout card = column();
    card.setBackground(background(0xdd101013));
    card.setPadding(dp(16), dp(11), dp(16), dp(11));
    card.setOnClickListener(v -> subscription());
    subTitle = text("", 15, TEXT);
    subTitle.setTypeface(Typeface.create("sans-serif-medium", 0));
    subTitle.setCompoundDrawables(
        icon(R.drawable.link, 17, MUTED), null, icon(R.drawable.chevron, 16, MUTED), null);
    subTitle.setCompoundDrawablePadding(dp(8));
    add(card, subTitle, 26, 0);
    title = text("", 13, MUTED);
    add(card, title, 26, 2);
    LinearLayout subRow = new LinearLayout(this);
    subRow.addView(card, new LinearLayout.LayoutParams(0, -1, 1));
    subRow.addView(new Space(this), dp(8), 1);
    subRow.addView(button("Обновить", this::refresh), dp(100), -1);
    add(home, subRow, 80, 0);
    home.addView(new Space(this), 1, dp(22));
    ping = button("Пинг", this::probe);
    summary();
    PackageInfo installed = Updates.installed(this);
    if (!prefs.contains("onboarded")
        && !prefs.contains("body")
        && !prefs.contains("mode")
        && installed.firstInstallTime == installed.lastUpdateTime) welcome();
    else {
      prefs.edit().putBoolean("onboarded", true).apply();
      Updates.schedule(this);
      if (saved == null && Updates.OPEN.equals(getIntent().getAction())) showRelease();
    }
    if (prefs.contains("body")) {
      startup = saved == null && !Updates.OPEN.equals(getIntent().getAction());
      loadProfiles(profiles(), -1, false);
    }
  }

  Dialog setupDialog;
  Button vpnGrant, notificationsGrant;

  void permissionStatus() {
    boolean vpn = VpnService.prepare(this) == null;
    vpnGrant.setText(vpn ? "✓   VPN разрешён" : "Разрешить VPN");
    vpnGrant.setEnabled(!vpn);
    vpnGrant.setTextColor(vpn ? GREEN : TEXT);
    boolean granted = getSystemService(NotificationManager.class).areNotificationsEnabled();
    notificationsGrant.setText(granted ? "✓   Уведомления включены" : "Разрешить уведомления");
    notificationsGrant.setEnabled(!granted);
    notificationsGrant.setTextColor(granted ? GREEN : TEXT);
  }

  void welcome() {
    setupDialog = new Dialog(this, android.R.style.Theme_Material_NoActionBar);
    ScrollView scroll = new ScrollView(this);
    scroll.setBackgroundColor(BG);
    scroll.setFillViewport(true);
    scroll.setOnApplyWindowInsetsListener(
        (v, i) -> {
          int pad = Math.max(dp(24), (v.getWidth() - dp(400)) / 2);
          v.setPadding(
              pad,
              i.getSystemWindowInsetTop() + dp(24),
              pad,
              i.getSystemWindowInsetBottom() + dp(20));
          return i;
        });
    LinearLayout panel = column();
    scroll.addView(panel);
    TextView logo = text("  pulse", 21, TEXT);
    android.graphics.drawable.Drawable mark = getDrawable(R.drawable.pulse);
    mark.setBounds(0, 0, dp(34), dp(34));
    logo.setCompoundDrawables(mark, null, null, null);
    logo.setTypeface(Typeface.DEFAULT_BOLD);
    add(panel, logo, 48, 0);
    TextView heading = text("Первый запуск", 28, TEXT);
    heading.setTypeface(Typeface.DEFAULT_BOLD);
    add(panel, heading, 56, 28);
    panel.addView(text("Разрешения можно выдать сейчас или позже в настройках.", 15, MUTED));
    add(panel, text("УВЕДОМЛЕНИЯ", 12, GREEN), 32, 24);
    panel.addView(
        text(
            "Статус подключения и новые версии Pulse. Без уведомлений обновления видны в"
                + " приложении.",
            15,
            MUTED));
    notificationsGrant =
        button(
            "",
            () -> {
              if (Build.VERSION.SDK_INT >= 33 && !prefs.getBoolean("asked", false))
                askNotifications();
              else
                startActivity(
                    new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                        .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName()));
            });
    add(panel, notificationsGrant, 52, 14);
    add(panel, text("VPN", 12, GREEN), 32, 20);
    panel.addView(
        text(
            "Android запросит согласие на создание туннеля. Выдача разрешения может отключить"
                + " другой VPN. Pulse подключится по вашей команде.",
            15,
            MUTED));
    vpnGrant =
        button(
            "",
            () -> {
              Intent request = VpnService.prepare(this);
              if (request != null) startActivityForResult(request, 5);
              else permissionStatus();
            });
    add(panel, vpnGrant, 52, 14);
    if ((Build.VERSION.SDK_INT >= 28
            && getSystemService(ActivityManager.class).isBackgroundRestricted())
        || getSystemService(android.net.ConnectivityManager.class).getRestrictBackgroundStatus()
            == android.net.ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED)
      setting(panel, "Проверить ограничения в фоне", () -> appInfo(getPackageName()));
    panel.addView(new Space(this), new LinearLayout.LayoutParams(-1, 0, 1));
    Button next = button("Продолжить", () -> setupDialog.dismiss());
    next.setBackground(background(LIGHT));
    next.setTextColor(BG);
    add(panel, next, 56, 30);
    setupDialog.setContentView(scroll);
    setupDialog.setOnDismissListener(
        d -> {
          if (isDestroyed() || isChangingConfigurations()) return;
          setupDialog = null;
          prefs.edit().putBoolean("onboarded", true).apply();
          Updates.schedule(this);
          checkRelease(false);
        });
    permissionStatus();
    setupDialog.show();
    enter(panel);
  }

  void centerPower() {
    int pad =
        (int)
            ((connect.getWidth()
                    - connect.getPaint().measureText(connect.getText().toString())
                    - dp(29))
                / 2);
    if (pad > 0 && connect.getPaddingLeft() != pad) connect.setPadding(pad, 0, pad, 0);
  }

  void enter(View v) {
    v.setTranslationY(dp(14));
    v.setAlpha(0f);
    v.animate()
        .translationY(0)
        .alpha(1)
        .setDuration(260)
        .setInterpolator(new android.view.animation.DecelerateInterpolator())
        .start();
  }

  void refresh() {
    List<JSONObject> all = profiles();
    if (all.isEmpty()) subscription();
    else if (all.stream().noneMatch(r -> r.optString("url").startsWith("https://")))
      note("Ключи добавлены вручную");
    else loadProfiles(all, -2, true);
  }

  void setting(LinearLayout panel, String label, Runnable action) {
    Button item = button(label, action);
    item.setGravity(Gravity.CENTER_VERTICAL);
    item.setPadding(dp(16), 0, dp(16), 0);
    item.setCompoundDrawables(null, null, icon(R.drawable.chevron, 16, MUTED), null);
    add(panel, item, 54, 6);
  }

  void option(LinearLayout panel, String label, String key, int fallback, int... values) {
    String[] choices = new String[values.length];
    for (int i = 0; i < values.length; i++) choices[i] = String.valueOf(values[i]);
    setting(panel, label + "   ·   " + prefs.getInt(key, fallback), () -> {});
    Button item = (Button) panel.getChildAt(panel.getChildCount() - 1);
    item.setOnClickListener(
        v ->
            new AlertDialog.Builder(this)
                .setTitle(label)
                .setItems(
                    choices,
                    (d, i) -> {
                      prefs.edit().putInt(key, values[i]).apply();
                      item.setText(label + "   ·   " + values[i]);
                      changed();
                    })
                .show());
  }

  void appInfo(String pkg) {
    try {
      startActivity(
          new Intent(
              android.provider.Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
              android.net.Uri.parse("package:" + pkg)));
    } catch (Exception e) {
      note("Настройки приложения недоступны");
    }
  }

  void toggleSetting(LinearLayout panel, String label, String key, boolean fallback) {
    Switch toggle = new Switch(this);
    toggle.setText(label);
    toggle.setTextSize(14);
    toggle.setTextColor(TEXT);
    toggle.setBackground(background(PANEL));
    toggle.setPadding(dp(16), 0, dp(16), 0);
    toggle.setChecked(prefs.getBoolean(key, fallback));
    toggle.setOnCheckedChangeListener(
        (v, checked) -> {
          prefs.edit().putBoolean(key, checked).apply();
          if (key.equals("auto_update")) {
            Updates.schedule(this);
            if (checked) {
              askNotifications();
              checkRelease(false);
            }
          } else if (key.equals("ipv6") || key.equals("tcp_fast_open")) changed();
        });
    add(panel, toggle, 54, 6);
  }

  void settings() {
    Dialog dialog = new Dialog(this, android.R.style.Theme_Material_NoActionBar);
    ScrollView scroll = new ScrollView(this);
    scroll.setBackgroundColor(BG);
    scroll.setOnApplyWindowInsetsListener(
        (v, i) -> {
          v.setPadding(
              dp(18),
              i.getSystemWindowInsetTop() + dp(8),
              dp(18),
              i.getSystemWindowInsetBottom() + dp(20));
          return i;
        });
    LinearLayout panel = column();
    scroll.addView(panel);
    Button back = button("‹   Настройки", dialog::dismiss);
    back.setBackgroundColor(Color.TRANSPARENT);
    back.setTextSize(21);
    back.setGravity(Gravity.CENTER_VERTICAL);
    add(panel, back, 52, 0);
    add(panel, text("ПОДКЛЮЧЕНИЕ", 12, GREEN), 28, 16);
    setting(panel, "Маршруты, приложения и DNS", this::routing);
    setting(panel, "Экспорт и импорт маршрутов", this::routeShare);
    toggleSetting(panel, "Подключаться при запуске", "connect_start", false);
    toggleSetting(panel, "IPv6 через VPN", "ipv6", false);
    toggleSetting(panel, "TCP Fast Open", "tcp_fast_open", false);
    option(panel, "Параллельные проверки", "threads", 48, 8, 16, 32, 48, 64, 96);
    option(panel, "MTU", "mtu", 1500, 1280, 1360, 1400, 1420, 1500);
    option(panel, "Тайм-аут пинга, мс", "timeout", 3000, 1000, 2000, 3000, 5000);
    option(panel, "Проверка VPN, с", "interval", 60, 30, 60, 120, 300);
    add(panel, text("ОБНОВЛЕНИЯ", 12, GREEN), 28, 18);
    toggleSetting(panel, "Обновлять подписки при запуске", "refresh_start", false);
    setting(panel, "Обновить подписки", this::refresh);
    setting(panel, "Управление подписками", this::subscription);
    toggleSetting(panel, "Искать обновления Pulse", "auto_update", true);
    setting(
        panel,
        "Уведомления Android",
        () ->
            startActivity(
                new Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                    .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName())));
    setting(
        panel,
        "Обновить Pulse   ·   " + version() + " (" + Updates.installed(this).versionCode + ")",
        () -> checkRelease(true));
    setting(panel, "Разрешения Pulse", this::welcome);
    add(panel, text("ДИАГНОСТИКА", 12, GREEN), 28, 18);
    setting(panel, "Журнал подключения", this::journal);
    setting(panel, "Фоновая работа приложений", () -> picker(null));
    dialog.setContentView(scroll);
    dialog.show();
    enter(panel);
  }

  void backgroundHelp(String pkg, String label) {
    String mode = prefs.getString("mode", "All");
    boolean listed = prefs.getStringSet("apps", Collections.emptySet()).contains(pkg);
    boolean vpn = mode.equals("All") || (mode.equals("Only") == listed);
    boolean data =
        getSystemService(android.net.ConnectivityManager.class).getRestrictBackgroundStatus()
            == android.net.ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED;
    new AlertDialog.Builder(this)
        .setTitle(label)
        .setMessage(
            "Маршрут по настройкам · "
                + (vpn ? "VPN" : "напрямую")
                + "\nОграничение трафика Pulse · "
                + (data ? "да" : "нет")
                + "\n\n"
                + "Если сообщения приходят с задержкой, проверьте уведомления, фоновый трафик и"
                + " расход батареи. После смены маршрута переподключите VPN.")
        .setPositiveButton("Приложение", (d, i) -> appInfo(pkg))
        .setNegativeButton("Pulse", (d, i) -> appInfo(getPackageName()))
        .show();
  }

  String version() {
    try {
      return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
    } catch (Exception e) {
      return "?";
    }
  }

  final SharedPreferences.OnSharedPreferenceChangeListener releaseListener =
      (p, key) -> {
        if ("release".equals(key) && !isDestroyed()) renderBadge();
      };
  Button updateBadge;
  boolean checking;
  Future<?> download;

  void renderBadge() {
    boolean show = Updates.available(this) != null;
    if (show && updateBadge.getVisibility() != View.VISIBLE) enter(updateBadge);
    updateBadge.setVisibility(show ? View.VISIBLE : View.GONE);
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
                    new AlertDialog.Builder(this)
                        .setMessage("Не удалось проверить версию")
                        .setPositiveButton(
                            "Открыть GitHub", (d, i) -> openWeb(Updates.WEB + "latest"))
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
    new AlertDialog.Builder(this)
        .setTitle("Pulse " + Updates.label(r))
        .setMessage(
            r.optString("notes")
                .split("## Windows", 2)[0]
                .replace("## Android", "")
                .replaceAll("(?m)^Android build: [0-9]+", "")
                .trim())
        .setPositiveButton(
            "Скачать · " + (r.optLong("size") / 1048576) + " МБ", (d, i) -> downloadRelease(r))
        .setNegativeButton("Позже", null)
        .show();
  }

  void downloadRelease(JSONObject r) {
    ProgressBar bar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
    bar.setMax(100);
    AlertDialog dialog =
        new AlertDialog.Builder(this)
            .setTitle("Загрузка Pulse")
            .setView(bar)
            .setCancelable(false)
            .setNegativeButton(
                "Отмена",
                (d, i) -> {
                  if (download != null) download.cancel(true);
                })
            .show();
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
                              bar.setProgress(n);
                              dialog.setTitle(
                                  n == 100 ? "Проверка подписи…" : "Загрузка · " + n + "%");
                            }));
                runOnUiThread(
                    () -> {
                      if (isDestroyed() || !dialog.isShowing()) return;
                      dialog.dismiss();
                      new AlertDialog.Builder(this)
                          .setTitle("Pulse " + Updates.label(r))
                          .setMessage(
                              "Подпись и SHA-256 проверены. Установка прервёт активное"
                                  + " VPN-соединение.")
                          .setPositiveButton("Установить", (d, i) -> installRelease())
                          .setNegativeButton("Позже", null)
                          .show();
                    });
              } catch (Exception e) {
                Journal.error(this, "Загрузка APK", e);
                runOnUiThread(
                    () -> {
                      if (!isDestroyed() && dialog.isShowing()) {
                        dialog.dismiss();
                        note(
                            e instanceof SecurityException
                                ? "Проверка APK не пройдена"
                                : "Не удалось загрузить обновление");
                      }
                    });
              }
            });
  }

  void installRelease() {
    try {
      if (!getPackageManager().canRequestPackageInstalls()) {
        startActivityForResult(
            new Intent(
                android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                android.net.Uri.parse("package:" + getPackageName())),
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

  void askNotifications() {
    if (Build.VERSION.SDK_INT >= 33
        && checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS)
            != PackageManager.PERMISSION_GRANTED) {
      prefs.edit().putBoolean("asked", true).apply();
      requestPermissions(new String[] {android.Manifest.permission.POST_NOTIFICATIONS}, 3);
    }
  }

  @Override
  public void onRequestPermissionsResult(int code, String[] permissions, int[] results) {
    super.onRequestPermissionsResult(code, permissions, results);
    if (code == 3) {
      if (setupDialog != null) permissionStatus();
      Updates.notifyAvailable(this);
    }
  }

  @Override
  protected void onNewIntent(Intent intent) {
    super.onNewIntent(intent);
    if (Updates.OPEN.equals(intent.getAction())) showRelease();
  }

  void openWeb(String url) {
    try {
      startActivity(new Intent(Intent.ACTION_VIEW, android.net.Uri.parse(url)));
    } catch (ActivityNotFoundException e) {
      note("Нет браузера");
    }
  }

  void journal() {
    String log = Journal.read(this);
    new AlertDialog.Builder(this)
        .setTitle("Pulse " + version())
        .setMessage(log.isEmpty() ? "Журнал пуст" : log)
        .setPositiveButton("Закрыть", null)
        .setNeutralButton(
            "Копировать",
            (d, i) ->
                getSystemService(android.content.ClipboardManager.class)
                    .setPrimaryClip(ClipData.newPlainText("Pulse", log)))
        .setNegativeButton("Очистить", (d, i) -> prefs.edit().remove("journal").apply())
        .show();
  }

  boolean starsOnly;

  int latency(int index) {
    String value = times.getOrDefault(nodes.optJSONObject(index).optString("key"), "");
    return value.endsWith(" мс") ? Integer.parseInt(value.split(" ")[0]) : Integer.MAX_VALUE;
  }

  void choose() {
    if (nodes.length() == 0) {
      subscription();
      return;
    }
    Dialog dialog = new Dialog(this, android.R.style.Theme_Material_NoActionBar);
    LinearLayout panel = column();
    panel.setBackgroundColor(0xff0e0e11);
    panel.setOnApplyWindowInsetsListener(
        (v, i) -> {
          v.setPadding(
              dp(16), dp(8) + i.getSystemWindowInsetTop(), dp(16), i.getSystemWindowInsetBottom());
          return i;
        });
    LinearLayout toolbar = new LinearLayout(this);
    Button back = button("‹  Серверы", dialog::dismiss);
    back.setBackgroundColor(Color.TRANSPARENT);
    back.setTextSize(18);
    back.setGravity(Gravity.CENTER_VERTICAL);
    toolbar.addView(back, new LinearLayout.LayoutParams(0, -1, 1));
    if (ping.getParent() != null) ((ViewGroup) ping.getParent()).removeView(ping);
    toolbar.addView(ping, dp(120), -1);
    add(panel, toolbar, 48, 0);
    EditText search = new EditText(this);
    search.setHint("Поиск сервера");
    search.setSingleLine();
    search.setTextSize(15);
    search.setPadding(dp(14), 0, dp(14), 0);
    search.setBackground(background(PANEL));
    leading(search, R.drawable.search, 18, MUTED);
    add(panel, search, 48, 12);
    LinearLayout filters = new LinearLayout(this);
    Button stars = button(starsOnly ? "★ Избранные" : "☆ Все", () -> {});
    stars.setOnClickListener(
        v -> {
          starsOnly = !starsOnly;
          stars.setText(starsOnly ? "★ Избранные" : "☆ Все");
          rebuildRows();
          enter(list);
        });
    String[] sorts = {"По имени", "По пингу", "По подписке"};
    Button sort = button(sorts[sortMode()], () -> {});
    sort.setOnClickListener(
        v -> {
          int mode = (sortMode() + 1) % 3;
          prefs.edit().putInt("sort", mode).apply();
          sort.setText(sorts[mode]);
          rebuildRows();
          enter(list);
        });
    filters.addView(stars, new LinearLayout.LayoutParams(0, -1, 1));
    filters.addView(new Space(this), dp(10), 1);
    filters.addView(sort, new LinearLayout.LayoutParams(0, -1, 1));
    add(panel, filters, 46, 10);
    query = "";
    rebuildRows();
    search.addTextChangedListener(
        new TextWatcher() {
          public void beforeTextChanged(CharSequence s, int a, int b, int c) {}

          public void afterTextChanged(Editable s) {}

          public void onTextChanged(CharSequence s, int a, int b, int c) {
            query = s.toString().toLowerCase(Locale.ROOT);
            rebuildRows();
          }
        });
    list = new ListView(this);
    list.setDivider(null);
    list.setAdapter(servers);
    list.setOnItemClickListener(
        (v, row, i, id) -> {
          int index = shownNodes.get(i);
          if (index < -1) {
            String group = nodes.optJSONObject(-index - 2).optString("country");
            if (!expanded.add(group)) expanded.remove(group);
            rebuildRows();
            enter(list);
            return;
          }
          prefs
              .edit()
              .putString("selected", index == -1 ? "" : nodes.optJSONObject(index).optString("key"))
              .apply();
          summary();
          if (Tunnel.active) startService(new Intent(this, Tunnel.class).setAction(Tunnel.SELECT));
          dialog.dismiss();
        });
    panel.addView(list, new LinearLayout.LayoutParams(-1, 0, 1));
    dialog.setContentView(panel);
    dialog.setOnDismissListener(
        d -> {
          list.setAdapter(null);
          list = null;
        });
    dialog.show();
    enter(panel);
  }

  int sortMode() {
    return prefs.getInt("sort", prefs.getBoolean("fast", false) ? 1 : 0);
  }

  void rebuildRows() {
    shownNodes.clear();
    shownNodes.add(-1);
    byCountry.clear();
    for (int i = 0; i < nodes.length(); i++) {
      JSONObject n = nodes.optJSONObject(i);
      if (starsOnly
          && !prefs.getStringSet("stars", Collections.emptySet()).contains(n.optString("key")))
        continue;
      String country = n.optString("country");
      if (!(n.optString("name") + " " + country + " " + n.optString("proto"))
          .toLowerCase(Locale.ROOT)
          .contains(query)) continue;
      byCountry.computeIfAbsent(country, k -> new ArrayList<>()).add(i);
    }
    boolean fast = sortMode() == 1;
    Comparator<Integer> order =
        fast
            ? Comparator.comparingInt(this::latency)
            : Comparator.comparing(
                i -> nodes.optJSONObject(i).optString("name"), String.CASE_INSENSITIVE_ORDER);
    List<Map.Entry<String, List<Integer>>> groups = new ArrayList<>(byCountry.entrySet());
    if (sortMode() != 2) {
      for (List<Integer> group : byCountry.values()) group.sort(order);
      groups.sort((a, b) -> order.compare(a.getValue().get(0), b.getValue().get(0)));
    }
    for (Map.Entry<String, List<Integer>> e : groups) {
      List<Integer> group = e.getValue();
      if (group.size() > 1 && !e.getKey().isEmpty() && query.isEmpty()) {
        shownNodes.add(-group.get(0) - 2);
        if (!expanded.contains(e.getKey())) continue;
      }
      shownNodes.addAll(group);
    }
    servers.notifyDataSetChanged();
  }

  final BaseAdapter servers =
      new BaseAdapter() {
        public int getCount() {
          return shownNodes.size();
        }

        public Object getItem(int i) {
          int k = shownNodes.get(i);
          return nodes.optJSONObject(k < -1 ? -k - 2 : k);
        }

        public long getItemId(int i) {
          return i;
        }

        public View getView(int i, View old, ViewGroup parent) {
          JSONObject n = (JSONObject) getItem(i);
          String key = i == 0 ? "" : n.optString("key");
          boolean group = shownNodes.get(i) < -1;
          boolean selected = !group && key.equals(prefs.getString("selected", ""));
          LinearLayout row = old == null ? new LinearLayout(Main.this) : (LinearLayout) old;
          if (old == null) {
            row.addView(text("", 16, TEXT), new LinearLayout.LayoutParams(0, -2, 1));
            row.addView(text("", 12, MUTED));
            TextView star = text("", 23, MUTED);
            star.setGravity(Gravity.CENTER);
            row.addView(star, dp(48), dp(48));
          }
          row.setBackground(null);
          row.setPadding(dp(12), dp(10), dp(12), dp(10));
          row.setMinimumHeight(dp(60));
          row.setGravity(Gravity.CENTER_VERTICAL);
          if (selected) row.setBackground(background(0xff18322f));
          String name = i == 0 ? "Авто — самый быстрый" : n.optString("name");
          if (group)
            name = new Locale("", n.optString("country")).getDisplayCountry(new Locale("ru"));
          if (name.isEmpty()) name = n.optString("host");
          TextView label = (TextView) row.getChildAt(0);
          label.setText((i == 0 ? "" : flag(n)) + name);
          label.setTextColor(selected ? GREEN : TEXT);
          label.setCompoundDrawables(null, null, null, null);
          if (i == 0) leading(label, R.drawable.zap, 18, TEXT);
          label.setMaxLines(2);
          label.setEllipsize(TextUtils.TruncateAt.END);

          String detail = i == 0 ? "" : n.optString("proto") + "   " + times.getOrDefault(key, "");
          if (group)
            detail =
                byCountry.get(n.optString("country")).size()
                    + (expanded.contains(n.optString("country")) ? "   ⌄" : "   ›");
          if (group) {
            int best = Integer.MAX_VALUE;
            for (int idx : byCountry.get(n.optString("country")))
              best = Math.min(best, latency(idx));
            if (best < Integer.MAX_VALUE) detail = best + " мс   ·   " + detail;
          }
          TextView info = (TextView) row.getChildAt(1);
          info.setText(detail + (selected ? "   ✓" : ""));
          info.setTextColor(selected ? GREEN : MUTED);
          TextView star = (TextView) row.getChildAt(2);
          star.setVisibility(group || i == 0 ? View.GONE : View.VISIBLE);
          boolean fav = prefs.getStringSet("stars", Collections.emptySet()).contains(key);
          star.setText(fav ? "★" : "☆");
          star.setTextColor(fav ? 0xfffbbf24 : MUTED);
          star.setContentDescription(fav ? "Убрать из избранного" : "В избранное");
          star.setOnClickListener(
              v -> {
                Set<String> keys =
                    new HashSet<>(prefs.getStringSet("stars", Collections.emptySet()));
                if (!keys.add(key)) keys.remove(key);
                prefs.edit().putStringSet("stars", keys).apply();
                rebuildRows();
              });
          return row;
        }
      };

  boolean startup;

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
    if (all.isEmpty()) {
      editSource(all, 0);
      return;
    }
    String[] names = new String[all.size() + 1];
    for (int i = 0; i < all.size(); i++)
      names[i] =
          (all.get(i).optString("url").startsWith("https://") ? "Подписка " : "Ключ ") + (i + 1);
    names[all.size()] = "+   Добавить";
    new AlertDialog.Builder(this)
        .setTitle("Мои подписки")
        .setItems(
            names,
            (d, i) -> {
              if (i == all.size()) {
                editSource(all, i);
                return;
              }
              new AlertDialog.Builder(this)
                  .setTitle(names[i])
                  .setItems(
                      new String[] {"Изменить", "Обновить", "Удалить"},
                      (a, k) -> {
                        if (k == 0) editSource(all, i);
                        if (k == 1) loadProfiles(all, i, true);
                        if (k == 2)
                          new AlertDialog.Builder(this)
                              .setMessage("Удалить источник и его серверы?")
                              .setPositiveButton(
                                  "Удалить",
                                  (q, w) -> {
                                    if (loading) return;
                                    all.remove(i);
                                    if (all.isEmpty()) {
                                      if (Tunnel.active)
                                        startService(
                                            new Intent(this, Tunnel.class).setAction(Tunnel.STOP));
                                      generation++;
                                      remaining = 0;
                                      ping.setText("Пинг");
                                      nodes = new JSONArray();
                                      times.clear();
                                      prefs
                                          .edit()
                                          .remove("url")
                                          .remove("body")
                                          .remove("extra")
                                          .remove("selected")
                                          .remove("stars")
                                          .remove("prefer")
                                          .apply();
                                      summary();
                                      rebuildRows();
                                    } else loadProfiles(all, -1, true);
                                  })
                              .setNegativeButton("Отмена", null)
                              .show();
                      })
                  .show();
            })
        .show();
  }

  void editSource(List<JSONObject> all, int index) {
    EditText url = new EditText(this);
    url.setHint("https://… или ключ сервера");
    url.setPadding(dp(18), 0, dp(18), 0);
    url.setTextSize(15);
    url.setMinimumHeight(dp(54));
    url.setBackground(background(PANEL));
    url.setSingleLine();
    url.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
    if (index < all.size()) url.setText(all.get(index).optString("url"));
    url.selectAll();
    new AlertDialog.Builder(this)
        .setTitle("Подписка")
        .setView(url)
        .setPositiveButton(
            "Загрузить",
            (d, w) -> {
              String input = url.getText().toString().trim();
              if (input.isEmpty() || input.startsWith("http://")) {
                note("Укажите HTTPS-ссылку или ключ");
                return;
              }
              for (int i = 0; i < all.size(); i++)
                if (i != index && input.equals(all.get(i).optString("url"))) {
                  note("Уже добавлено");
                  return;
                }
              try {
                JSONObject item = new JSONObject().put("url", input);
                if (index == all.size()) all.add(item);
                else all.set(index, item);
                loadProfiles(all, index, true);
              } catch (JSONException e) {
                note("Неверная ссылка");
              }
            })
        .setNegativeButton("Отмена", null)
        .show();
  }

  void loadProfiles(List<JSONObject> all, int target, boolean save) {
    if (loading) return;
    loading = true;
    summary();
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
            String body = all.get(0).getString("body");
            String input = all.get(0).getString("url");
            JSONObject result = Profile.parse(this, body, extra);
            JSONArray parsed = result.getJSONArray("nodes");
            runOnUiThread(
                () -> {
                  loading = false;
                  if (isDestroyed()) return;
                  generation++;
                  remaining = 0;
                  ping.setText("Пинг");
                  times.clear();
                  nodes = parsed;
                  String key = prefs.getString("selected", "");
                  boolean keep = false;
                  for (int i = 0; i < nodes.length(); i++)
                    keep |= key.equals(nodes.optJSONObject(i).optString("key"));
                  SharedPreferences.Editor edit = prefs.edit();
                  if (!keep) edit.remove("selected");
                  if (save)
                    edit.putString("url", input)
                        .putString("body", body)
                        .putString("extra", extra.toString());
                  edit.apply();
                  summary();
                  rebuildRows();
                  if (result.optInt("skipped") > 0)
                    note("Пропущено XHTTP: " + result.optInt("skipped"));
                  servers.notifyDataSetChanged();
                  if (startup) {
                    if (!save
                        && prefs.getBoolean("refresh_start", false)
                        && all.stream().anyMatch(r -> r.optString("url").startsWith("https://"))) {
                      refresh();
                      return;
                    }
                    startup = false;
                    if (!Tunnel.active && prefs.getBoolean("connect_start", false)) toggle();
                  }
                  if (save) {
                    Journal.add(this, "Подписка · серверов " + nodes.length());
                    note(
                        stale > 0
                            ? "Не обновлено источников · " + stale
                            : "Серверов · " + nodes.length());
                    changed();
                  }
                });
          } catch (Exception e) {
            runOnUiThread(
                () -> {
                  startup = false;
                  Journal.error(this, "Подписка", e);
                  loading = false;
                  summary();
                  note("Не удалось загрузить. Проверьте ссылку и сеть");
                });
          }
        });
  }

  void toggle() {
    if (Tunnel.active) {
      startService(new Intent(this, Tunnel.class).setAction(Tunnel.STOP));
      return;
    }
    if (nodes.length() == 0) {
      subscription();
      return;
    }
    if ("Only".equals(prefs.getString("mode", "All"))
        && prefs.getStringSet("apps", Collections.emptySet()).isEmpty()) {
      note("Выберите хотя бы одно приложение");
      routing();
      return;
    }
    Intent request = VpnService.prepare(this);
    if (request != null) startActivityForResult(request, 1);
    else startForegroundService(new Intent(this, Tunnel.class));
  }

  @Override
  protected void onActivityResult(int request, int result, Intent data) {
    super.onActivityResult(request, result, data);
    if (request == 5 && setupDialog != null) permissionStatus();
    if (request == 4
        && getPackageManager().canRequestPackageInstalls()
        && UpdateFile.file(this).isFile()) installRelease();
    if (request == 1 && result == RESULT_OK) startForegroundService(new Intent(this, Tunnel.class));
  }

  void probe() {
    if (nodes.length() == 0) return;
    int batch = ++generation;
    if (remaining > 0) {
      remaining = 0;
      ping.setText("Пинг");
      return;
    }
    JSONArray snapshot = nodes;
    remaining = snapshot.length();
    ping.setText("Стоп  ·  0%");
    String body = prefs.getString("body", "");
    io.execute(
        () -> {
          try {
            JSONObject config = Profile.parse(this, body).getJSONObject("config");
            if (batch != generation) return;
            io.nekohasekai.libbox.PulseProber core = Libbox.newPulseProber(config.toString());
            ExecutorService probes = Executors.newFixedThreadPool(prefs.getInt("threads", 48));
            try {
              CompletableFuture<?>[] tasks = new CompletableFuture<?>[snapshot.length()];
              for (int i = 0; i < tasks.length; i++) {
                int index = i;
                String key = snapshot.optJSONObject(i).optString("key");
                tasks[i] =
                    CompletableFuture.runAsync(
                        () -> {
                          if (generation != batch) return;
                          int delay = core.delay("n" + index, prefs.getInt("timeout", 3000));
                          runOnUiThread(
                              () -> {
                                if (generation != batch) return;
                                times.put(key, delay < 0 ? "—" : Math.max(1, delay) + " мс");
                                remaining--;
                                if (remaining % 8 == 0) {
                                  ping.setText(
                                      remaining == 0
                                          ? "Пинг"
                                          : "Стоп  ·  "
                                              + (100 - 100 * remaining / tasks.length)
                                              + "%");
                                  if (remaining == 0) {
                                    List<Integer> ok = new ArrayList<>();
                                    for (int j = 0; j < nodes.length(); j++)
                                      if (latency(j) < Integer.MAX_VALUE) ok.add(j);
                                    ok.sort(Comparator.comparingInt(Main.this::latency));
                                    JSONArray best = new JSONArray();
                                    for (int j = 0; j < Math.min(25, ok.size()); j++)
                                      best.put(nodes.optJSONObject(ok.get(j)).optString("key"));
                                    prefs.edit().putString("prefer", best.toString()).apply();
                                    Journal.add(
                                        Main.this,
                                        "Пинг · доступны " + ok.size() + " из " + nodes.length());
                                    rebuildRows();
                                  } else servers.notifyDataSetChanged();
                                  summary();
                                }
                              });
                        },
                        probes);
              }
              CompletableFuture.allOf(tasks).join();
            } finally {
              probes.shutdown();
              core.close();
            }
          } catch (Exception e) {
            runOnUiThread(
                () -> {
                  if (generation != batch) return;
                  remaining = 0;
                  ping.setText("Пинг");
                  Journal.error(this, "Пинг", e);
                  note("Не удалось запустить проверку");
                });
          }
        });
  }

  boolean validDns(String value) {
    if (Arrays.asList("cloudflare", "google", "quad9", "adguard").contains(value)) return true;
    if (android.util.Patterns.IP_ADDRESS.matcher(value).matches()) return true;
    try {
      java.net.URI u = new java.net.URI(value);
      return u.getHost() != null
          && u.getUserInfo() == null
          && u.getPort() != 0
          && u.getPort() <= 65535
          && u.getFragment() == null
          && u.getQuery() == null
          && Arrays.asList("https", "tls", "quic", "h3", "tcp", "udp").contains(u.getScheme());
    } catch (Exception e) {
      return false;
    }
  }

  void routeShare() {
    android.content.ClipboardManager clip =
        getSystemService(android.content.ClipboardManager.class);
    String prefix = "pulse://routing/";
    new AlertDialog.Builder(this)
        .setTitle("Маршруты")
        .setItems(
            new String[] {"Скопировать ссылку", "Импортировать из буфера"},
            (d, i) -> {
              try {
                if (i == 0) {
                  JSONObject r =
                      new JSONObject()
                          .put("apps_mode", prefs.getString("mode", "All"))
                          .put(
                              "apps",
                              new JSONArray(prefs.getStringSet("apps", Collections.emptySet())))
                          .put("dns", prefs.getString("dns", "cloudflare"));
                  for (String k : new String[] {"ru_direct", "block_ads", "bypass_lan"})
                    r.put(k, prefs.getBoolean(k, k.equals("bypass_lan")));
                  clip.setPrimaryClip(
                      ClipData.newPlainText(
                          "Pulse",
                          prefix
                              + android.util.Base64.encodeToString(
                                  r.toString().getBytes(StandardCharsets.UTF_8), 11)));
                  note("Маршруты скопированы");
                  return;
                }
                ClipData data = clip.getPrimaryClip();
                if (data == null || data.getItemCount() == 0) throw new JSONException("empty");
                String raw = String.valueOf(data.getItemAt(0).getText()).trim();
                if (raw.length() > 131072) throw new JSONException("size");
                if (raw.startsWith(prefix))
                  raw =
                      new String(
                          android.util.Base64.decode(
                              raw.substring(prefix.length()), android.util.Base64.URL_SAFE),
                          StandardCharsets.UTF_8);
                JSONObject r = new JSONObject(raw);
                String mode = r.getString("apps_mode"), dns = r.getString("dns");
                int idx = Arrays.asList(modes).indexOf(mode);
                if (idx < 0 || !validDns(dns)) throw new JSONException("settings");
                Set<String> selected = new HashSet<>();
                JSONArray packages = r.getJSONArray("apps");
                for (int j = 0; j < packages.length(); j++) {
                  String pkg = packages.getString(j);
                  if (!pkg.equals(getPackageName())
                      && getPackageManager()
                              .checkPermission(android.Manifest.permission.INTERNET, pkg)
                          == PackageManager.PERMISSION_GRANTED) selected.add(pkg);
                }
                if (mode.equals("Only") && selected.isEmpty()) {
                  note("Нет подходящих приложений для этого режима");
                  return;
                }
                SharedPreferences.Editor edit =
                    prefs
                        .edit()
                        .putString("mode", mode)
                        .putStringSet("apps", selected)
                        .putString("dns", dns);
                for (String k : new String[] {"ru_direct", "block_ads", "bypass_lan"})
                  edit.putBoolean(k, r.getBoolean(k));
                new AlertDialog.Builder(this)
                    .setTitle("Заменить маршруты?")
                    .setMessage(
                        labels[idx]
                            + " · "
                            + selected.size()
                            + " из "
                            + packages.length()
                            + " приложений\nDNS · "
                            + dns
                            + "\n"
                            + "Будут заменены настройки рекламы, локальной сети и российских"
                            + " сайтов.")
                    .setPositiveButton(
                        "Применить",
                        (a, b) -> {
                          edit.apply();
                          changed();
                          note("Маршруты сохранены");
                        })
                    .setNegativeButton("Отмена", null)
                    .show();
              } catch (Exception e) {
                note("Не удалось прочитать маршруты Pulse");
              }
            })
        .show();
  }

  void routing() {
    LinearLayout panel = new LinearLayout(this);
    panel.setOrientation(LinearLayout.VERTICAL);
    panel.setPadding(dp(20), dp(10), dp(20), dp(12));
    RadioGroup group = new RadioGroup(this);
    for (int i = 0; i < modes.length; i++) {
      RadioButton radio = new RadioButton(this);
      radio.setText(labels[i]);
      radio.setId(i + 1);
      group.addView(radio);
      if (modes[i].equals(prefs.getString("mode", "All"))) group.check(i + 1);
    }
    group.setOnCheckedChangeListener(
        (g, id) -> {
          if (id > 0) {
            prefs.edit().putString("mode", modes[id - 1]).apply();
            changed();
          }
        });
    panel.addView(group);
    Button apps =
        button(
            "Выбрать приложения  ·  " + prefs.getStringSet("apps", Collections.emptySet()).size(),
            () -> picker(panel));
    add(panel, apps, 50, 6);
    String[] keys = {"ru_direct", "block_ads", "bypass_lan"};
    String[] options = {
      "Российские сайты напрямую", "Блокировать рекламу", "Локальная сеть напрямую"
    };
    for (int i = 0; i < keys.length; i++) {
      String key = keys[i];
      CheckBox box = new CheckBox(this);
      box.setText(options[i]);
      box.setChecked(prefs.getBoolean(key, i == 2));
      box.setOnCheckedChangeListener(
          (v, b) -> {
            prefs.edit().putBoolean(key, b).apply();
            changed();
          });
      panel.addView(box);
    }
    String[] dns = {"cloudflare", "google", "quad9", "adguard", "Свой DNS"};
    Button resolver = button("DNS   ·   " + prefs.getString("dns", dns[0]), () -> {});
    resolver.setOnClickListener(
        v ->
            new AlertDialog.Builder(this)
                .setTitle("DNS")
                .setItems(
                    dns,
                    (d, i) -> {
                      if (i == 4) {
                        EditText field = new EditText(this);
                        field.setSingleLine();
                        field.setHint("https://dns.example/dns-query");
                        field.setText(prefs.getString("dns", "cloudflare"));
                        field.selectAll();
                        new AlertDialog.Builder(this)
                            .setTitle("Свой DNS")
                            .setView(field)
                            .setPositiveButton(
                                "Сохранить",
                                (dialog, k) -> {
                                  String value = field.getText().toString().trim();
                                  if (!validDns(value)) {
                                    note("Неверный адрес DNS");
                                    return;
                                  }
                                  prefs.edit().putString("dns", value).apply();
                                  resolver.setText("DNS   ·   " + value);
                                  changed();
                                })
                            .setNegativeButton("Отмена", null)
                            .show();
                        return;
                      }
                      prefs.edit().putString("dns", dns[i]).apply();
                      resolver.setText("DNS   ·   " + dns[i]);
                      changed();
                    })
                .show());
    add(panel, resolver, 48, 6);
    ScrollView scroll = new ScrollView(this);
    scroll.addView(panel);
    new AlertDialog.Builder(this)
        .setTitle("Маршруты")
        .setView(scroll)
        .setPositiveButton("Готово", null)
        .show();
  }

  void picker(LinearLayout panelParent) {
    boolean inspect = panelParent == null;
    PackageManager pm = getPackageManager();
    android.util.LruCache<String, android.graphics.drawable.Drawable> icons =
        new android.util.LruCache<>(64);
    Set<String> selected = new HashSet<>(prefs.getStringSet("apps", Collections.emptySet()));
    EditText search = new EditText(this);
    search.setHint("Найти приложение");
    search.setPadding(dp(14), 0, dp(14), 0);
    search.setTextSize(15);
    search.setBackground(background(PANEL));
    leading(search, R.drawable.search, 18, MUTED);
    search.setSingleLine();
    LinearLayout panel = new LinearLayout(this);
    panel.setOrientation(LinearLayout.VERTICAL);
    panel.setPadding(dp(12), dp(10), dp(12), 0);
    add(panel, search, 48, 0);
    ListView choices = new ListView(this);
    panel.addView(choices, new LinearLayout.LayoutParams(-1, dp(370)));
    List<ApplicationInfo> all = new ArrayList<>(), shown = new ArrayList<>();
    Map<String, String> names = new HashMap<>();
    BaseAdapter adapter =
        new BaseAdapter() {
          public int getCount() {
            return shown.size();
          }

          public Object getItem(int i) {
            return shown.get(i);
          }

          public long getItemId(int i) {
            return i;
          }

          public View getView(int i, View old, ViewGroup parent) {
            ApplicationInfo a = shown.get(i);
            CheckedTextView v =
                (CheckedTextView)
                    (old != null
                        ? old
                        : getLayoutInflater()
                            .inflate(
                                android.R.layout.simple_list_item_multiple_choice, parent, false));
            v.setTextSize(15);
            v.setText(names.get(a.packageName));
            if (inspect) v.setCheckMarkDrawable(null);
            v.setChecked(!inspect && selected.contains(a.packageName));
            android.graphics.drawable.Drawable icon = icons.get(a.packageName);
            if (icon == null) {
              icon = a.loadIcon(pm);
              icons.put(a.packageName, icon);
            }
            icon.setBounds(0, 0, dp(32), dp(32));
            v.setCompoundDrawables(icon, null, null, null);
            v.setCompoundDrawablePadding(dp(12));
            return v;
          }
        };
    choices.setAdapter(adapter);
    choices.setOnItemClickListener(
        (v, row, i, id) -> {
          String pkg = shown.get(i).packageName;
          if (inspect) {
            backgroundHelp(pkg, names.get(pkg));
            return;
          }
          if (!selected.add(pkg)) selected.remove(pkg);
          adapter.notifyDataSetChanged();
        });
    Runnable filter =
        () -> {
          String q = search.getText().toString().toLowerCase(Locale.ROOT);
          shown.clear();
          for (ApplicationInfo a : all)
            if ((names.get(a.packageName) + " " + a.packageName)
                .toLowerCase(Locale.ROOT)
                .contains(q)) shown.add(a);
          adapter.notifyDataSetChanged();
        };
    search.addTextChangedListener(
        new TextWatcher() {
          public void beforeTextChanged(CharSequence s, int start, int count, int after) {}

          public void onTextChanged(CharSequence s, int start, int before, int count) {
            filter.run();
          }

          public void afterTextChanged(Editable s) {}
        });
    AlertDialog dialog =
        new AlertDialog.Builder(this)
            .setTitle(inspect ? "Фоновая работа" : "Приложения")
            .setView(panel)
            .setPositiveButton(
                inspect ? "Закрыть" : "Сохранить",
                (d, i) -> {
                  if (inspect) return;
                  prefs.edit().putStringSet("apps", selected).apply();
                  ((Button) panelParent.getChildAt(1))
                      .setText("Выбрать приложения  ·  " + selected.size());
                  changed();
                })
            .setNegativeButton(inspect ? null : "Отмена", null)
            .show();
    dialog.getButton(-1).setEnabled(false);
    io.execute(
        () -> {
          List<ApplicationInfo> items = pm.getInstalledApplications(0);
          items.removeIf(
              a ->
                  a.packageName.equals(getPackageName())
                      || !a.enabled
                      || pm.checkPermission("android.permission.INTERNET", a.packageName)
                          != PackageManager.PERMISSION_GRANTED);
          for (ApplicationInfo a : items) names.put(a.packageName, a.loadLabel(pm).toString());
          items.sort(
              Comparator.comparing((ApplicationInfo a) -> !selected.contains(a.packageName))
                  .thenComparing(a -> names.get(a.packageName), String.CASE_INSENSITIVE_ORDER));
          runOnUiThread(
              () -> {
                if (!dialog.isShowing()) return;
                all.addAll(items);
                selected.retainAll(names.keySet());
                filter.run();
                dialog.getButton(-1).setEnabled(true);
              });
        });
  }
}
