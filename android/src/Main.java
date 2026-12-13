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
  final ExecutorService probes = Executors.newFixedThreadPool(48);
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
  String lastStatus = "";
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
    String label =
        live
            ? String.format(
                Locale.ROOT,
                "ЗАЩИЩЕНО   ·   %02d:%02d:%02d",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60)
            : busy ? "ПОДКЛЮЧЕНИЕ…" : status.startsWith("Ошибка") ? "ОШИБКА" : "НЕ ПОДКЛЮЧЕНО";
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
    root.setBackground(
        new android.graphics.drawable.LayerDrawable(
            new android.graphics.drawable.Drawable[] {
              new android.graphics.drawable.ColorDrawable(BG), wallpaper, light
            }));
  }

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
                ? "TUN   ·   автовыбор"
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
  }

  @Override
  protected void onPause() {
    handler.removeCallbacks(tick);
    super.onPause();
  }

  @Override
  protected void onDestroy() {
    generation++;
    io.execute(probes::shutdown);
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
    ImageButton gear = new ImageButton(this);
    gear.setImageResource(R.drawable.settings);
    gear.setScaleType(ImageView.ScaleType.FIT_CENTER);
    gear.setPadding(dp(12), dp(12), dp(12), dp(12));
    gear.setBackgroundColor(Color.TRANSPARENT);
    gear.setContentDescription("Маршруты");
    gear.setOnClickListener(v -> routing());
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
    add(home, card, 80, 0);
    home.addView(new Space(this), 1, dp(22));
    ping = button("Пинг", this::probe);
    summary();
    if (prefs.contains("body")) load(prefs.getString("body", ""), false);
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
            return;
          }
          prefs
              .edit()
              .putString("selected", index == -1 ? "" : nodes.optJSONObject(index).optString("key"))
              .apply();
          summary();
          changed();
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
  }

  void rebuildRows() {
    shownNodes.clear();
    shownNodes.add(-1);
    byCountry.clear();
    for (int i = 0; i < nodes.length(); i++) {
      JSONObject n = nodes.optJSONObject(i);
      String country = n.optString("country");
      if (!(n.optString("name") + " " + country + " " + n.optString("proto"))
          .toLowerCase(Locale.ROOT)
          .contains(query)) continue;
      byCountry.computeIfAbsent(country, k -> new ArrayList<>()).add(i);
    }
    for (Map.Entry<String, List<Integer>> e : byCountry.entrySet()) {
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
          LinearLayout row = new LinearLayout(Main.this);
          row.setPadding(dp(12), dp(10), dp(12), dp(10));
          row.setMinimumHeight(dp(60));
          row.setGravity(Gravity.CENTER_VERTICAL);
          if (selected) row.setBackground(background(0xff18322f));
          String name = i == 0 ? "Авто — самый быстрый" : n.optString("name");
          if (group)
            name = new Locale("", n.optString("country")).getDisplayCountry(new Locale("ru"));
          if (name.isEmpty()) name = n.optString("host");
          TextView label = text((i == 0 ? "" : flag(n)) + name, 16, selected ? GREEN : TEXT);
          if (i == 0) leading(label, R.drawable.zap, 18, TEXT);
          label.setMaxLines(2);
          label.setEllipsize(TextUtils.TruncateAt.END);
          row.addView(label, new LinearLayout.LayoutParams(0, -2, 1));
          String detail = i == 0 ? "" : n.optString("proto") + "   " + times.getOrDefault(key, "");
          if (group)
            detail =
                byCountry.get(n.optString("country")).size()
                    + (expanded.contains(n.optString("country")) ? "   ⌄" : "   ›");
          row.addView(text(detail, 12, MUTED));
          if (selected) row.addView(text("   ✓", 17, GREEN));
          return row;
        }
      };

  void subscription() {
    EditText url = new EditText(this);
    url.setHint("https://… или ключ сервера");
    url.setPadding(dp(18), 0, dp(18), 0);
    url.setTextSize(15);
    url.setMinimumHeight(dp(54));
    url.setBackground(background(PANEL));
    url.setSingleLine();
    url.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
    url.setText(prefs.getString("url", ""));
    url.selectAll();
    new AlertDialog.Builder(this)
        .setTitle("Подписка")
        .setView(url)
        .setPositiveButton("Загрузить", (d, w) -> load(url.getText().toString().trim(), true))
        .setNegativeButton("Отмена", null)
        .show();
  }

  void load(String input, boolean save) {
    if (loading) return;
    loading = true;
    summary();
    io.execute(
        () -> {
          try {
            String body =
                save && input.startsWith("https://")
                    ? new String(Profile.download(this, input, true), StandardCharsets.UTF_8)
                    : input;
            JSONObject result = Profile.parse(this, body);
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
                  if (save) edit.putString("url", input).putString("body", body);
                  edit.apply();
                  summary();
                  rebuildRows();
                  if (result.optInt("skipped") > 0)
                    note("Пропущено XHTTP: " + result.optInt("skipped"));
                  servers.notifyDataSetChanged();
                  if (save) changed();
                });
          } catch (Exception e) {
            runOnUiThread(
                () -> {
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
            try {
              CompletableFuture<?>[] tasks = new CompletableFuture<?>[snapshot.length()];
              for (int i = 0; i < tasks.length; i++) {
                int index = i;
                String key = snapshot.optJSONObject(i).optString("key");
                tasks[i] =
                    CompletableFuture.runAsync(
                        () -> {
                          if (generation != batch) return;
                          int delay = core.delay("n" + index);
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
                                  servers.notifyDataSetChanged();
                                  summary();
                                }
                              });
                        },
                        probes);
              }
              CompletableFuture.allOf(tasks).join();
            } finally {
              core.close();
            }
          } catch (Exception e) {
            runOnUiThread(
                () -> {
                  if (generation != batch) return;
                  remaining = 0;
                  ping.setText("Пинг");
                  note("Не удалось запустить проверку");
                });
          }
        });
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
    String[] dns = {"cloudflare", "google", "quad9", "adguard"};
    Button resolver = button("DNS   ·   " + prefs.getString("dns", dns[0]), () -> {});
    resolver.setOnClickListener(
        v ->
            new AlertDialog.Builder(this)
                .setTitle("DNS")
                .setItems(
                    dns,
                    (d, i) -> {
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
    PackageManager pm = getPackageManager();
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
            v.setChecked(selected.contains(a.packageName));
            android.graphics.drawable.Drawable icon = a.loadIcon(pm);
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
            .setTitle("Приложения")
            .setView(panel)
            .setPositiveButton(
                "Сохранить",
                (d, i) -> {
                  prefs.edit().putStringSet("apps", selected).apply();
                  ((Button) panelParent.getChildAt(1))
                      .setText("Выбрать приложения  ·  " + selected.size());
                  changed();
                })
            .setNegativeButton("Отмена", null)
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
