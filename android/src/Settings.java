package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.content.*;
import android.content.ClipboardManager;
import android.content.pm.*;
import android.graphics.drawable.Drawable;
import android.text.*;
import android.view.*;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.function.*;
import org.json.*;

/** Settings pages: general, routing, connection and subscriptions. */
final class Settings {
  private static final String[] MODES = {"All", "Exclude", "Only"};
  private static final String[] MODE_NAMES = {
    "Все через VPN", "Кроме выбранных", "Только выбранные"
  };
  private static final String[] DNS = {"cloudflare", "google", "quad9", "adguard"};
  private static final String[] DNS_NAMES = {"Cloudflare", "Google", "Quad9", "AdGuard"};
  private final Main m;
  private Stage.Layer layer;
  private Widgets.Segments tabs;
  private FrameLayout body;
  private int tab;

  Settings(Main m) {
    this.m = m;
  }

  private SharedPreferences prefs() {
    return m.prefs;
  }

  void open(int index) {
    if (layer != null) {
      tabs.choose(index);
      return;
    }
    tab = index;
    LinearLayout page = column(m);
    add(page, m.stage.header("Настройки"), 56, 0);
    tabs =
        new Widgets.Segments(
            m,
            new String[] {"Общие", "Маршруты", "Сеть", "Подписки"},
            index,
            i -> {
              int side = i > tab ? 1 : -1;
              tab = i;
              render(side);
            });
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(-1, dp(42));
    p.setMargins(dp(16), dp(2), dp(16), dp(4));
    page.addView(tabs, p);
    body = new FrameLayout(m);
    page.addView(body, new LinearLayout.LayoutParams(-1, 0, 1));
    cascade(render(0), 12, 22);
    layer = m.stage.page(page, () -> layer = null);
  }

  /** Redraws the open tab after its data changed. */
  void refresh() {
    if (layer != null) render(0);
  }

  /** Shows the open tab; it comes from the given side and pushes the old one out. */
  private LinearLayout render(int side) {
    View old = body.getChildAt(body.getChildCount() - 1);
    int y = side == 0 && old != null ? old.getScrollY() : 0;
    if (side == 0 || still()) body.removeAllViews();
    else if (old != null)
      old.animate()
          .alpha(0)
          .translationX(-side * dp(48))
          .setDuration(MED)
          .setInterpolator(EASE)
          .withLayer()
          .withEndAction(() -> body.removeView(old))
          .start();
    ScrollView scroll = new ScrollView(m);
    LinearLayout list = column(m);
    list.setPadding(dp(16), dp(4), dp(16), dp(28));
    scroll.addView(list);
    body.addView(scroll, new FrameLayout.LayoutParams(-1, -1));
    if (tab == 0) general(list);
    if (tab == 1) routing(list);
    if (tab == 2) network(list);
    if (tab == 3) subscriptions(list);
    if (side != 0) {
      scroll.setAlpha(0);
      scroll.setTranslationX(side * dp(48));
      scroll
          .animate()
          .alpha(1)
          .translationX(0)
          .setDuration(GROUP)
          .setInterpolator(EASE)
          .withLayer()
          .start();
    } else if (y > 0) scroll.post(() -> scroll.scrollTo(0, y));
    return list;
  }

  private void section(LinearLayout list, String name) {
    TextView v = label(m, name.toUpperCase(new Locale("ru")), 11.5f, FAINT, semi);
    v.setLetterSpacing(.04f);
    v.setPadding(dp(4), dp(22), 0, dp(8));
    if (android.os.Build.VERSION.SDK_INT >= 28) v.setAccessibilityHeading(true);
    list.addView(v, -1, -2);
  }

  private LinearLayout line(LinearLayout list, String name, String hint) {
    LinearLayout v = row(m);
    v.setBackground(box(SURF, SURF_HI, 0, 10));
    springy(v);
    v.setPadding(dp(14), dp(11), dp(14), dp(11));
    v.setMinimumHeight(dp(54));
    LinearLayout texts = column(m);
    texts.addView(label(m, name, 14, TEXT, regular));
    if (!hint.isEmpty()) {
      TextView h = label(m, hint, 12, MUTED, regular);
      h.setLineSpacing(dp(2), 1);
      h.setPadding(0, dp(4), 0, 0);
      texts.addView(h);
    }
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, -2, 1);
    p.rightMargin = dp(12);
    v.addView(texts, p);
    add(list, v, LinearLayout.LayoutParams.WRAP_CONTENT, 6);
    return v;
  }

  private TextView action(LinearLayout list, String name, String hint, String value, Runnable run) {
    LinearLayout v = line(list, name, hint);
    TextView t = label(m, value, 13, MUTED, regular);
    t.setSingleLine();
    t.setEllipsize(TextUtils.TruncateAt.MIDDLE);
    t.setMaxWidth(dp(150));
    v.addView(t);
    ImageView arrow = new ImageView(m);
    arrow.setImageResource(R.drawable.ic_chevron);
    arrow.setColorFilter(FAINT);
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(dp(14), dp(14));
    p.leftMargin = dp(8);
    v.addView(arrow, p);
    v.setOnClickListener(x -> run.run());
    return t;
  }

  private void toggle(
      LinearLayout list, String name, String hint, String key, boolean fallback, Runnable after) {
    LinearLayout v = line(list, name, hint);
    boolean[] on = {prefs().getBoolean(key, fallback)};
    Widgets.Toggle knob = new Widgets.Toggle(m, on[0]);
    v.addView(knob, dp(38), dp(22));
    v.setOnClickListener(
        x -> {
          on[0] = !on[0];
          knob.set(on[0]);
          prefs().edit().putBoolean(key, on[0]).apply();
          if (after != null) after.run();
        });
    v.setAccessibilityDelegate(
        new View.AccessibilityDelegate() {
          @Override
          public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
            super.onInitializeAccessibilityNodeInfo(host, info);
            info.setClassName(Switch.class.getName());
            info.setCheckable(true);
            info.setChecked(on[0]);
          }
        });
  }

  private void number(
      LinearLayout list,
      String name,
      String hint,
      String key,
      int fallback,
      IntFunction<String> show,
      int... values) {
    TextView[] value = new TextView[1];
    value[0] =
        action(
            list,
            name,
            hint,
            show.apply(prefs().getInt(key, fallback)),
            () -> {
              Stage.Sheet s = m.stage.sheet(name);
              for (int n : values)
                s.choice(
                    show.apply(n),
                    TEXT,
                    n == prefs().getInt(key, fallback),
                    () -> {
                      prefs().edit().putInt(key, n).apply();
                      value[0].setText(show.apply(n));
                      if (key.equals("mtu")) m.changed();
                    });
              s.show();
            });
  }

  private void general(LinearLayout list) {
    section(list, "Запуск");
    toggle(list, "Подключаться при запуске", "", "connect_start", false, null);
    toggle(list, "Обновлять подписки при запуске", "", "refresh_start", false, null);
    section(list, "Обновления");
    toggle(
        list,
        "Искать обновления Pulse",
        "",
        "auto_update",
        true,
        () -> {
          Updates.schedule(m);
          if (prefs().getBoolean("auto_update", true)) {
            m.askNotifications();
            m.checkRelease(false);
          }
        });
    action(
        list,
        "Проверить сейчас",
        "",
        m.version() + " (" + Updates.installed(m).versionCode + ")",
        () -> m.checkRelease(true));
    section(list, "Система");
    action(list, "Уведомления Android", "", "", m::notificationSettings);
    action(list, "Разрешения Pulse", "", "", m::welcome);
    action(
        list,
        "Фоновая работа приложений",
        "Если уведомления приходят с задержкой",
        "",
        () -> apps(true));
    action(list, "Журнал подключения", "", "", this::journal);
  }

  private void journal() {
    String log = Journal.read(m);
    m.stage
        .sheet("Журнал")
        .log(log.isEmpty() ? "Журнал пуст" : log)
        .button(
            "Очистить",
            0,
            () -> {
              prefs().edit().remove("journal").apply();
              return true;
            })
        .button(
            "Копировать",
            1,
            () -> {
              clipboard().setPrimaryClip(ClipData.newPlainText("Pulse", log));
              m.note("Журнал скопирован");
              return true;
            })
        .show();
  }

  private ClipboardManager clipboard() {
    return m.getSystemService(ClipboardManager.class);
  }

  private int mode() {
    return Math.max(0, Arrays.asList(MODES).indexOf(prefs().getString("mode", "All")));
  }

  private int selectedApps() {
    return prefs().getStringSet("apps", Collections.emptySet()).size();
  }

  private void routing(LinearLayout list) {
    section(list, "Приложения");
    String[] hints = {
      "Весь трафик телефона идёт через VPN.",
      "Эти приложения ходят напрямую, остальные через VPN.",
      "Через VPN только эти приложения, остальное напрямую."
    };
    int now = mode();
    TextView hint = label(m, hints[now], 12.5f, MUTED, regular);
    LinearLayout picker = column(m);
    Runnable show =
        () -> {
          int i = mode();
          hint.setText(
              i == 2 && selectedApps() == 0
                  ? "Для подключения выберите хотя бы одно приложение."
                  : hints[i]);
          hint.setTextColor(i == 2 && selectedApps() == 0 ? AMBER : MUTED);
          picker.setVisibility(i == 0 ? View.GONE : View.VISIBLE);
        };
    Widgets.Segments seg =
        new Widgets.Segments(
            m,
            new String[] {"Все", "Кроме", "Только"},
            now,
            i -> {
              prefs().edit().putString("mode", MODES[i]).apply();
              boolean hidden = picker.getVisibility() != View.VISIBLE;
              show.run();
              if (hidden && i > 0) rise(picker, GROUP);
              m.changed();
            });
    add(list, seg, 42, 0);
    hint.setPadding(dp(4), dp(10), dp(4), dp(4));
    list.addView(hint);
    action(picker, "Выбрать приложения", "", String.valueOf(selectedApps()), () -> apps(false));
    list.addView(picker, -1, -2);
    show.run();

    section(list, "Маршрутизация");
    toggle(
        list,
        "Российские сайты напрямую",
        "Домены .ru / .рф и российские IP мимо VPN: быстрее, без капчи",
        "ru_direct",
        false,
        m::changed);
    toggle(
        list,
        "Блокировать рекламу и трекеры",
        "Для всех приложений, на уровне DNS и маршрутов",
        "block_ads",
        false,
        m::changed);
    toggle(
        list,
        "Локальная сеть напрямую",
        "Роутер, принтеры и телевизор остаются доступны",
        "bypass_lan",
        true,
        m::changed);
    section(list, "Поделиться маршрутами");
    action(list, "Экспорт", "Скопировать маршруты в буфер обмена", "", this::exportRoutes);
    action(list, "Импорт", "Вставить маршруты из буфера обмена", "", this::importRoutes);
  }

  private static String dnsName(String value) {
    int i = Arrays.asList(DNS).indexOf(value);
    return i < 0 ? value : DNS_NAMES[i];
  }

  private void network(LinearLayout list) {
    section(list, "DNS");
    TextView[] value = new TextView[1];
    value[0] =
        action(
            list,
            "Сервер DNS",
            "Запросы шифруются и идут через VPN: провайдер их не видит и не подменяет.",
            dnsName(prefs().getString("dns", DNS[0])),
            () -> dns(value[0]));
    section(list, "Соединение");
    toggle(
        list,
        "TCP Fast Open",
        "Быстрее открываются новые соединения, если сервер поддерживает",
        "tcp_fast_open",
        false,
        m::changed);
    toggle(
        list,
        "IPv6 через VPN",
        "Выключено: IPv6 отсекается, сайты сразу идут по IPv4",
        "ipv6",
        false,
        m::changed);
    number(
        list,
        "MTU",
        "1400–1500, если сайты грузятся не до конца или рвутся звонки",
        "mtu",
        1500,
        String::valueOf,
        1280,
        1360,
        1400,
        1420,
        1500);
    section(list, "Проверка пинга");
    number(
        list,
        "Одновременно",
        "Больше — быстрее проверка; меньше — точнее на слабом интернете",
        "threads",
        Finder.THREADS,
        String::valueOf,
        8,
        16,
        32,
        48,
        64,
        96);
    number(
        list,
        "Таймаут",
        "Самое долгое ожидание ответа; если остальные быстрые — меньше",
        "timeout",
        3000,
        n -> n / 1000 + " с",
        1000,
        2000,
        3000,
        5000);
    number(
        list,
        "Проверять соединение",
        "Как быстро автовыбор заметит, что сервер пропал",
        "interval",
        60,
        n -> n < 60 ? n + " с" : n / 60 + " мин",
        30,
        60,
        120,
        300);
  }

  private void dns(TextView value) {
    String now = prefs().getString("dns", DNS[0]);
    Consumer<String> save =
        v -> {
          prefs().edit().putString("dns", v).apply();
          value.setText(dnsName(v));
          m.changed();
        };
    Stage.Sheet s = m.stage.sheet("DNS");
    for (int i = 0; i < DNS.length; i++) {
      String v = DNS[i];
      s.choice(DNS_NAMES[i], TEXT, v.equals(now), () -> save.accept(v));
    }
    boolean custom = !Arrays.asList(DNS).contains(now);
    s.choice(
        "Свой DNS",
        TEXT,
        custom,
        () -> {
          Stage.Sheet edit = m.stage.sheet("Свой DNS");
          edit.text("Формат: https://хост/путь, tls://хост, quic://хост или просто IP");
          EditText field = edit.field("https://dns.example/dns-query", custom ? now : "", false);
          field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI);
          edit.button("Отмена")
              .button(
                  "Сохранить",
                  1,
                  () -> {
                    String v = field.getText().toString().trim();
                    if (!validDns(v)) {
                      m.note("Неверный адрес DNS");
                      return false;
                    }
                    save.accept(v);
                    return true;
                  })
              .show();
        });
    s.show();
  }

  static boolean validDns(String value) {
    if (Arrays.asList(DNS).contains(value)) return true;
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

  private void subscriptions(LinearLayout list) {
    List<JSONObject> all = m.profiles();
    section(list, "Мои подписки");
    if (all.isEmpty()) {
      TextView v = label(m, "Добавьте HTTPS-ссылку подписки или ключ сервера.", 14, MUTED, regular);
      v.setPadding(dp(4), dp(4), dp(4), dp(8));
      list.addView(v);
    }
    for (int i = 0; i < all.size(); i++) {
      int index = i;
      String url = all.get(i).optString("url");
      boolean link = url.startsWith("https://");
      String host = "";
      try {
        // The address holds an access token, so only the host is shown.
        host = String.valueOf(new java.net.URI(url).getHost());
      } catch (Exception ignored) {
        // Unusual links are still listed, without a host.
      }
      String name = (link ? "Подписка " : "Ключ ") + (i + 1);
      action(
          list,
          name,
          link && !host.equals("null") ? host : "",
          "",
          () -> {
            Stage.Sheet s = m.stage.sheet(name);
            s.choice("Изменить", TEXT, false, () -> m.editSource(all, index));
            if (link) s.choice("Обновить", TEXT, false, () -> m.loadProfiles(all, index, true));
            s.choice("Удалить", RED, false, () -> m.deleteSource(all, index, name));
            s.show();
          });
    }
    LinearLayout buttons = row(m);
    buttons.addView(
        new Widgets.Pill(m, R.drawable.ic_plus, "Добавить", () -> m.editSource(all, all.size())),
        new LinearLayout.LayoutParams(0, -1, 1));
    if (!all.isEmpty()) {
      LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, -1, 1);
      p.leftMargin = dp(10);
      buttons.addView(
          new Widgets.Pill(
              m, R.drawable.ic_refresh, m.loading ? "Обновление…" : "Обновить все", m::refresh),
          p);
    }
    add(list, buttons, 46, 14);
  }

  private static final String PREFIX = "pulse://routing/";
  private static final String[] FLAGS = {"ru_direct", "block_ads", "bypass_lan"};

  private void exportRoutes() {
    try {
      JSONObject r =
          new JSONObject()
              .put("apps_mode", prefs().getString("mode", "All"))
              .put("apps", new JSONArray(prefs().getStringSet("apps", Collections.emptySet())))
              .put("dns", prefs().getString("dns", "cloudflare"));
      for (String k : FLAGS) r.put(k, prefs().getBoolean(k, k.equals("bypass_lan")));
      byte[] raw = r.toString().getBytes(StandardCharsets.UTF_8);
      clipboard()
          .setPrimaryClip(
              ClipData.newPlainText("Pulse", PREFIX + android.util.Base64.encodeToString(raw, 11)));
      m.note("Маршруты скопированы");
    } catch (JSONException e) {
      throw new IllegalStateException(e);
    }
  }

  private void importRoutes() {
    try {
      ClipData data = clipboard().getPrimaryClip();
      if (data == null || data.getItemCount() == 0) throw new JSONException("empty");
      String raw = String.valueOf(data.getItemAt(0).getText()).trim();
      if (raw.length() > 131072) throw new JSONException("size");
      if (raw.startsWith(PREFIX))
        raw =
            new String(
                android.util.Base64.decode(
                    raw.substring(PREFIX.length()), android.util.Base64.URL_SAFE),
                StandardCharsets.UTF_8);
      JSONObject r = new JSONObject(raw);
      String mode = r.getString("apps_mode"), dns = r.getString("dns");
      int index = Arrays.asList(MODES).indexOf(mode);
      if (index < 0 || !validDns(dns)) throw new JSONException("settings");
      Set<String> selected = new HashSet<>();
      JSONArray packages = r.getJSONArray("apps");
      for (int j = 0; j < packages.length(); j++) {
        String pkg = packages.getString(j);
        if (!pkg.equals(m.getPackageName()) && online(pkg)) selected.add(pkg);
      }
      if (mode.equals("Only") && selected.isEmpty()) {
        m.note("Нет подходящих приложений для этого режима");
        return;
      }
      SharedPreferences.Editor edit =
          prefs()
              .edit()
              .putString("mode", mode)
              .putStringSet("apps", selected)
              .putString("dns", dns);
      for (String k : FLAGS) edit.putBoolean(k, r.getBoolean(k));
      m.stage
          .sheet("Заменить маршруты?")
          .text(
              MODE_NAMES[index]
                  + "\nПриложений: "
                  + selected.size()
                  + " из "
                  + packages.length()
                  + "\nDNS: "
                  + dnsName(dns)
                  + "\n\nЗаменятся и настройки рекламы, локальной сети и российских сайтов.")
          .button("Отмена")
          .button(
              "Применить",
              1,
              () -> {
                edit.apply();
                refresh();
                m.changed();
                m.note("Маршруты сохранены");
                return true;
              })
          .show();
    } catch (Exception e) {
      m.note("Не удалось прочитать маршруты Pulse");
    }
  }

  private boolean online(String pkg) {
    return m.getPackageManager().checkPermission(android.Manifest.permission.INTERNET, pkg)
        == PackageManager.PERMISSION_GRANTED;
  }

  /** Application list: chooses apps for routing, or explains background limits when inspecting. */
  private void apps(boolean inspect) {
    PackageManager pm = m.getPackageManager();
    Set<String> selected = new HashSet<>(prefs().getStringSet("apps", Collections.emptySet()));
    Set<String> before = new HashSet<>(selected);
    android.util.LruCache<String, Drawable> icons = new android.util.LruCache<>(96);
    List<ApplicationInfo> all = new ArrayList<>(), shown = new ArrayList<>();
    Map<String, String> names = new HashMap<>();
    LinearLayout page = column(m);
    LinearLayout header = m.stage.header(inspect ? "Фоновая работа" : "Приложения");
    TextView count = label(m, "", 13, MUTED, regular);
    count.setPadding(0, 0, dp(8), 0);
    header.addView(count);
    add(page, header, 56, 0);
    EditText search = m.stage.input("Найти приложение", R.drawable.ic_search);
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(-1, dp(44));
    p.setMargins(dp(16), 0, dp(16), dp(8));
    page.addView(search, p);
    ListView view = new ListView(m);
    view.setDivider(null);
    view.setSelector(new android.graphics.drawable.ColorDrawable(0));
    view.setPadding(dp(8), 0, dp(8), dp(16));
    view.setClipToPadding(false);
    page.addView(view, new LinearLayout.LayoutParams(-1, 0, 1));
    TextView wait = label(m, "Загружаю список…", 14, MUTED, regular);
    wait.setGravity(Gravity.CENTER);
    page.addView(wait, 1, new LinearLayout.LayoutParams(-1, dp(80)));
    Runnable total = () -> count.setText(inspect ? "" : "Выбрано: " + selected.size());
    total.run();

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
            String pkg = shown.get(i).packageName;
            LinearLayout v = (LinearLayout) old;
            if (v == null) {
              v = row(m);
              v.setPadding(dp(12), 0, dp(12), 0);
              v.addView(new ImageView(m), dp(34), dp(34));
              TextView t = label(m, "", 14, TEXT, regular);
              t.setSingleLine();
              t.setEllipsize(TextUtils.TruncateAt.END);
              LinearLayout.LayoutParams q = new LinearLayout.LayoutParams(0, -2, 1);
              q.setMargins(dp(14), 0, dp(12), 0);
              v.addView(t, q);
              if (!inspect) v.addView(new Widgets.Toggle(m, false), dp(38), dp(22));
              v.setLayoutParams(new AbsListView.LayoutParams(-1, dp(56)));
              v.setBackground(box(0x00141418, SURF, 0, 10));
            }
            ImageView image = (ImageView) v.getChildAt(0);
            Drawable icon = icons.get(pkg);
            image.setImageDrawable(icon);
            ((TextView) v.getChildAt(1)).setText(names.get(pkg));
            boolean on = selected.contains(pkg);
            if (!inspect) {
              Widgets.Toggle knob = (Widgets.Toggle) v.getChildAt(2);
              if (pkg.equals(v.getTag())) knob.set(on);
              else knob.jump(on);
              v.setContentDescription(names.get(pkg) + (on ? ", выбрано" : ", не выбрано"));
            }
            v.setTag(pkg);
            if (icon == null) {
              // Decoding icons here would make the list stutter.
              ApplicationInfo app = shown.get(i);
              View row = v;
              m.io.execute(
                  () -> {
                    if (!pkg.equals(row.getTag())) return;
                    Drawable loaded = app.loadIcon(pm);
                    m.runOnUiThread(
                        () -> {
                          icons.put(pkg, loaded);
                          if (pkg.equals(row.getTag())) image.setImageDrawable(loaded);
                        });
                  });
            }
            return v;
          }
        };
    view.setAdapter(adapter);
    view.setOnItemClickListener(
        (v, item, i, id) -> {
          String pkg = shown.get(i).packageName;
          if (inspect) {
            background(pkg, names.get(pkg));
            return;
          }
          if (!selected.add(pkg)) selected.remove(pkg);
          prefs().edit().putStringSet("apps", new HashSet<>(selected)).apply();
          total.run();
          adapter.notifyDataSetChanged();
        });
    Runnable filter =
        () -> {
          String q = search.getText().toString().trim().toLowerCase(Locale.ROOT);
          shown.clear();
          for (ApplicationInfo a : all)
            if ((names.get(a.packageName) + " " + a.packageName)
                .toLowerCase(Locale.ROOT)
                .contains(q)) shown.add(a);
          adapter.notifyDataSetChanged();
        };
    search.addTextChangedListener(
        new TextWatcher() {
          public void beforeTextChanged(CharSequence s, int a, int b, int c) {}

          public void onTextChanged(CharSequence s, int a, int b, int c) {}

          public void afterTextChanged(Editable s) {
            filter.run();
          }
        });
    m.stage.page(
        page,
        () -> {
          if (inspect || selected.equals(before)) return;
          refresh();
          m.changed();
        });
    m.io.execute(
        () -> {
          List<ApplicationInfo> items = pm.getInstalledApplications(0);
          items.removeIf(
              a ->
                  a.packageName.equals(m.getPackageName()) || !a.enabled || !online(a.packageName));
          Map<String, String> found = new HashMap<>();
          for (ApplicationInfo a : items) found.put(a.packageName, a.loadLabel(pm).toString());
          items.sort(
              Comparator.comparing((ApplicationInfo a) -> !before.contains(a.packageName))
                  .thenComparing(a -> found.get(a.packageName), String.CASE_INSENSITIVE_ORDER));
          m.runOnUiThread(
              () -> {
                if (m.isDestroyed()) return;
                names.putAll(found);
                all.addAll(items);
                // Removed applications leave the selection with the next change.
                selected.retainAll(names.keySet());
                total.run();
                wait.setVisibility(View.GONE);
                filter.run();
                rise(view, MED);
              });
        });
  }

  private void background(String pkg, String name) {
    boolean listed = prefs().getStringSet("apps", Collections.emptySet()).contains(pkg);
    int mode = mode();
    boolean vpn = mode == 0 || (mode == 2) == listed;
    boolean data =
        m.getSystemService(android.net.ConnectivityManager.class).getRestrictBackgroundStatus()
            == android.net.ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED;
    m.stage
        .sheet(name)
        .text(
            "Маршрут: "
                + (vpn ? "через VPN" : "напрямую")
                + "\nЭкономия трафика ограничивает Pulse: "
                + (data ? "да" : "нет")
                + "\n\nЕсли сообщения приходят с задержкой, проверьте уведомления, фоновый трафик"
                + " и расход батареи. После смены маршрута переподключите VPN.")
        .button(
            "Настройки Pulse",
            0,
            () -> {
              m.appInfo(m.getPackageName());
              return true;
            })
        .button(
            "Приложение",
            1,
            () -> {
              m.appInfo(pkg);
              return true;
            })
        .show();
  }
}
