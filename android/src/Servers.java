package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.animation.*;
import android.content.Context;
import android.graphics.*;
import android.os.Bundle;
import android.text.*;
import android.view.*;
import android.view.accessibility.AccessibilityNodeInfo;
import android.widget.*;
import java.util.*;
import java.util.regex.Pattern;
import org.json.*;

/** Search, sorting, latency check and the list of servers grouped by country. */
final class Servers extends LinearLayout {
  private static final Pattern LTE =
      Pattern.compile("(?<![\\p{L}\\p{N}])(LTE|БС|WHITELIST)(?![\\p{L}\\p{N}])");
  private static final Locale RU = new Locale("ru");
  private static final String[] SORTS = {"По имени", "По пингу", "Как в подписке"};

  static final class Node {
    int index;
    String key, name, country, code, proto;
    boolean lte;
  }

  private final Main m;
  private final EditText search;
  private final Widgets.Pill ping;
  private final ScrollView scroll;
  private final LinearLayout column;
  private final TextView empty;
  private final List<Node> nodes = new ArrayList<>();
  private final Map<String, Node> byKey = new HashMap<>();
  private final Map<String, View> cache = new HashMap<>();
  private final Set<String> open = new HashSet<>(Collections.singleton("LTE"));

  /** Whether the only group was already unfolded once. */
  private boolean unfolded;

  private Set<String> stars = new HashSet<>();
  private String query = "", selected = "";
  private int seen = -1;
  private boolean busy;

  Servers(Main m) {
    super(m);
    this.m = m;
    setOrientation(VERTICAL);
    LinearLayout bar = row(m);
    bar.setPadding(dp(12), dp(4), dp(12), dp(8));
    search = m.stage.input("Поиск", R.drawable.ic_search);
    bar.addView(search, new LayoutParams(0, dp(42), 1));
    Widgets.IconButton sort =
        new Widgets.IconButton(m, R.drawable.ic_sort, "Сортировка", this::sort);
    LayoutParams p = new LayoutParams(dp(44), dp(44));
    p.leftMargin = dp(4);
    bar.addView(sort, p);
    ping = new Widgets.Pill(m, R.drawable.ic_gauge, "Пинг", m::probe);
    p = new LayoutParams(dp(98), dp(40));
    p.leftMargin = dp(4);
    bar.addView(ping, p);
    addView(bar, -1, -2);
    scroll = new ScrollView(m);
    scroll.setClipToPadding(false);
    column = Ui.column(m);
    column.setPadding(0, 0, 0, dp(16));
    scroll.addView(column);
    addView(scroll, new LayoutParams(-1, 0, 1));
    empty = label(m, "", 14, MUTED, regular);
    empty.setGravity(Gravity.CENTER);
    search.addTextChangedListener(
        new TextWatcher() {
          public void beforeTextChanged(CharSequence s, int a, int b, int c) {}

          public void onTextChanged(CharSequence s, int a, int b, int c) {}

          public void afterTextChanged(Editable s) {
            query = s.toString().trim().toLowerCase(RU);
            scroll.scrollTo(0, 0);
            rebuild(false);
          }
        });
  }

  static String country(String code) {
    return code.isEmpty() ? "Другие" : new Locale("", code).getDisplayCountry(RU);
  }

  static String count(int n) {
    int d = n % 10, h = n % 100;
    return n
        + (d == 1 && h != 11
            ? " сервер"
            : d >= 2 && d <= 4 && (h < 12 || h > 14) ? " сервера" : " серверов");
  }

  static int tone(int ms) {
    return ms <= 0 ? FAINT : ms < 200 ? GREEN : ms < 400 ? AMBER : RED;
  }

  static int delay(String key) {
    return Finder.auto.delay(key, System.currentTimeMillis());
  }

  Node node(String key) {
    return byKey.get(key);
  }

  int size() {
    return nodes.size();
  }

  /** "Country · name" unless the name already says the country. */
  static String title(Node n) {
    if (n.code.isEmpty() || n.name.toLowerCase(RU).contains(n.country.toLowerCase(RU)))
      return n.name;
    return n.country + " · " + n.name;
  }

  void set(JSONArray list) {
    nodes.clear();
    byKey.clear();
    cache.clear();
    for (int i = 0; i < list.length(); i++) {
      JSONObject o = list.optJSONObject(i);
      Node n = new Node();
      n.index = i;
      n.key = o.optString("key");
      n.name = o.optString("name");
      if (n.name.isEmpty()) n.name = o.optString("host");
      n.code = o.optString("country").toUpperCase(Locale.ROOT);
      n.country = country(n.code);
      n.proto = o.optString("proto");
      String upper = n.name.toUpperCase(RU);
      n.lte =
          LTE.matcher(upper).find()
              || upper.contains("БЕЛЫЕ СПИСК")
              || upper.contains("БЕЛЫЙ СПИС")
              || upper.contains("БЕЛЫХ СПИС")
              || upper.contains("ОБХОД");
      if (byKey.putIfAbsent(n.key, n) == null) nodes.add(n);
    }
    rebuild(false);
  }

  void clearSearch() {
    if (query.isEmpty()) return;
    search.setText("");
  }

  private void sort() {
    Stage.Sheet s = m.stage.sheet("Сортировка");
    for (int i = 0; i < SORTS.length; i++) {
      int mode = i;
      s.choice(
          SORTS[i],
          TEXT,
          m.sortMode() == i,
          () -> {
            m.prefs.edit().putInt("sort", mode).apply();
            rebuild(true);
          });
    }
    s.show();
  }

  private List<Node> sorted(List<Node> list) {
    List<Node> out = new ArrayList<>(list);
    int mode = m.sortMode();
    if (mode == 0)
      out.sort(Comparator.comparing((Node n) -> n.name, String.CASE_INSENSITIVE_ORDER));
    if (mode == 1) {
      // Delays may change while sorting, so they are read once.
      Map<Node, Integer> rank = new HashMap<>();
      for (Node n : out) {
        int d = delay(n.key);
        rank.put(n, d > 0 ? d : d == 0 ? 1 << 20 : 1 << 21);
      }
      out.sort(Comparator.comparing(rank::get));
    }
    return out;
  }

  /** Lays the list out again. Rows keep their views and glide to their new places. */
  void rebuild(boolean animate) {
    stars = new HashSet<>(m.prefs.getStringSet("stars", Collections.emptySet()));
    selected = m.prefs.getString("selected", "");
    Map<View, Integer> tops = new HashMap<>();
    if (animate && !still())
      for (int i = 0; i < column.getChildCount(); i++)
        tops.put(column.getChildAt(i), column.getChildAt(i).getTop());
    column.removeAllViews();

    List<Node> match = new ArrayList<>();
    for (Node n : nodes)
      if (query.isEmpty()
          || (n.name + " " + n.country + " " + n.code + " " + n.proto)
              .toLowerCase(RU)
              .contains(query)) match.add(n);
    if (query.isEmpty() && !nodes.isEmpty()) put("auto", () -> new Row(m, 0, null, null));
    List<Node> favourites = new ArrayList<>();
    for (Node n : match) if (stars.contains(n.key)) favourites.add(n);
    if (!favourites.isEmpty()) {
      header("Избранное", favourites.size(), true);
      for (Node n : sorted(favourites)) put("f:" + n.key, () -> new Row(m, 2, null, n));
    }
    if (!match.isEmpty()) header(query.isEmpty() ? "Серверы" : "Найдено", match.size(), false);

    Map<String, List<Node>> groups = new LinkedHashMap<>();
    for (Node n : sorted(match))
      groups.computeIfAbsent(n.lte ? "LTE" : n.code, k -> new ArrayList<>()).add(n);
    List<String> order = new ArrayList<>(groups.keySet());
    if (m.sortMode() == 0)
      order.sort(Comparator.comparing(k -> country(k), String.CASE_INSENSITIVE_ORDER));
    order.sort(Comparator.comparing(k -> k.equals("LTE") ? 0 : k.isEmpty() ? 2 : 1));
    boolean reveal = !query.isEmpty() && match.size() <= 60;
    if (order.size() == 1 && query.isEmpty() && !unfolded) unfolded = open.add(order.get(0));
    for (String id : order) {
      List<Node> list = groups.get(id);
      if (list.size() == 1 && !id.equals("LTE")) {
        put("n:" + list.get(0).key, () -> new Row(m, 2, null, list.get(0)));
        continue;
      }
      Fold fold = (Fold) cache.computeIfAbsent("c:" + id, k -> new Fold(m));
      fold.list = list;
      boolean show = reveal || (query.isEmpty() && open.contains(id));
      fold.set(show, false);
      Row head = (Row) put("g:" + id, () -> new Row(m, 1, fold, null));
      head.group = id;
      head.turn.jump(show ? 1 : 0);
      column.addView(fold, new LayoutParams(-1, -2));
    }
    if (match.isEmpty()) {
      empty.setText(nodes.isEmpty() ? "Серверов пока нет" : "Ничего не найдено");
      column.addView(empty, new LayoutParams(-1, dp(120)));
    }
    sync();
    if (!tops.isEmpty()) glide(tops);
  }

  private View put(String id, java.util.function.Supplier<View> make) {
    View v = cache.get(id);
    if (v == null) cache.put(id, v = make.get());
    settle(v);
    column.addView(v, new LayoutParams(-1, dp(56)));
    return v;
  }

  private void header(String text, int n, boolean favourite) {
    Head v = (Head) cache.computeIfAbsent(favourite ? "h:f" : "h:s", k -> new Head(m));
    v.text = text.toUpperCase(RU);
    v.count = String.valueOf(n);
    v.star = favourite;
    v.setContentDescription(text + ", " + n);
    v.invalidate();
    settle(v);
    column.addView(v, new LayoutParams(-1, dp(38)));
  }

  /** The list appears together with its page. */
  void enter() {
    scroll.scrollTo(0, 0);
    cascade(column, 14, 20);
  }

  private void glide(Map<View, Integer> tops) {
    column
        .getViewTreeObserver()
        .addOnPreDrawListener(
            new ViewTreeObserver.OnPreDrawListener() {
              @Override
              public boolean onPreDraw() {
                column.getViewTreeObserver().removeOnPreDrawListener(this);
                int from = scroll.getScrollY(), to = from + scroll.getHeight();
                for (int i = 0; i < column.getChildCount(); i++) {
                  View v = column.getChildAt(i);
                  Integer was = tops.get(v);
                  int now = v.getTop();
                  if (was == null) {
                    v.setAlpha(0);
                    v.animate().alpha(1).setDuration(MED).setInterpolator(EASE).start();
                  } else if (was != now
                      && (now < to && now + v.getHeight() > from
                          || was < to && was + v.getHeight() > from)) {
                    v.setTranslationY(was - now);
                    v.animate().translationY(0).setDuration(GROUP).setInterpolator(EASE).start();
                  }
                }
                return true;
              }
            });
  }

  /** Cheap refresh called by the activity while something may be changing. */
  void tick() {
    boolean running = Finder.running() || m.probing;
    int total = Finder.total, done = Finder.done.get();
    if (running) {
      float part = total == 0 ? 0 : Math.min(1, done / (float) total);
      ping.progress(part);
      ping.set(Math.round(part * 100) + "%");
      ping.setContentDescription("Остановить проверку");
    } else if (busy) {
      ping.progress(-1);
      ping.set("Пинг");
      // Reordering during a scan would move rows from under the finger.
      if (m.sortMode() == 1) rebuild(true);
    }
    busy = running;
    String now = m.prefs.getString("selected", "");
    int version = Finder.version + Tunnel.actualKey.hashCode();
    if (version == seen && now.equals(selected)) return;
    seen = version;
    selected = now;
    sync();
  }

  private void sync() {
    for (int i = 0; i < column.getChildCount(); i++) {
      View v = column.getChildAt(i);
      if (v instanceof Row) ((Row) v).sync();
      else if (v instanceof Fold)
        for (int j = 0; j < ((Fold) v).getChildCount(); j++)
          ((Row) ((Fold) v).getChildAt(j)).sync();
    }
  }

  private void star(String key) {
    if (!stars.add(key)) stars.remove(key);
    m.prefs.edit().putStringSet("stars", stars).apply();
    rebuild(true);
  }

  /**
   * Container of a country's servers. Its rows are created when it is opened for the first time.
   */
  private final class Fold extends LinearLayout {
    List<Node> list = Collections.emptyList();
    private List<Node> built = Collections.emptyList();
    private float part;
    private ValueAnimator anim;

    Fold(Context c) {
      super(c);
      setOrientation(VERTICAL);
      setVisibility(GONE);
    }

    void set(boolean show, boolean animate) {
      if (anim != null) anim.cancel();
      if (show) fill();
      float to = show ? 1 : 0;
      if (!animate || still()) {
        part = to;
        setVisibility(show ? VISIBLE : GONE);
        requestLayout();
        return;
      }
      setVisibility(VISIBLE);
      if (show && part == 0) cascade(this, 12, 16);
      anim = ValueAnimator.ofFloat(part, to).setDuration(GROUP);
      anim.setInterpolator(EASE);
      anim.addUpdateListener(
          a -> {
            part = (float) a.getAnimatedValue();
            requestLayout();
          });
      anim.addListener(
          new AnimatorListenerAdapter() {
            @Override
            public void onAnimationEnd(Animator a) {
              if (part == 0) setVisibility(GONE);
            }
          });
      anim.start();
    }

    private void fill() {
      if (built.equals(list)) return;
      built = new ArrayList<>(list);
      removeAllViews();
      for (Node n : list) {
        Row r = (Row) cache.computeIfAbsent("k:" + n.key, k -> new Row(m, 3, null, n));
        r.sync();
        addView(r, new LayoutParams(-1, dp(48)));
      }
    }

    @Override
    protected void onMeasure(int w, int h) {
      super.onMeasure(w, h);
      if (part < 1)
        setMeasuredDimension(getMeasuredWidth(), Math.round(getMeasuredHeight() * part));
    }
  }

  private static final class Head extends View {
    private final TextPaint semiText = paint(11.5f, semi), small = paint(11.5f, regular);
    private final Paint line = new Paint();
    String text = "", count = "";
    boolean star;

    Head(Context c) {
      super(c);
      semiText.setLetterSpacing(.04f);
      if (android.os.Build.VERSION.SDK_INT >= 28) setAccessibilityHeading(true);
    }

    @Override
    protected void onDraw(Canvas c) {
      float x = dp(20), y = getHeight() / 2f + dp(3);
      if (star) {
        Ui.icon(c, R.drawable.ic_starfill, x + dp(6), y, 12, AMBER);
        x += dp(19);
      }
      Ui.draw(c, text, x, y, semiText, MUTED);
      x += semiText.measureText(text) + dp(8);
      Ui.draw(c, count, x, y, small, FAINT);
      x += small.measureText(count) + dp(12);
      line.setColor(BORDER);
      c.drawRect(x, y, getWidth() - dp(20), y + Math.max(1, density), line);
    }
  }

  /**
   * One drawn row: 0 automatic mode, 1 country, 2 server with a flag, 3 server inside a country.
   */
  private final class Row extends Widgets.Tap {
    private final int kind;
    private final Fold fold;
    private final Node node;
    String group = "";
    private String name = "", sub = "", right = "";
    private String gone = "";
    private int rightTone = FAINT, goneTone = FAINT;
    private boolean fav;
    private float touch = -1;
    private final TextPaint title = paint(14, semi),
        small = paint(12, regular),
        value = paint(12.5f, semi);
    private final Anim on = new Anim(this, 0, FAST), turn = new Anim(this, 0, GROUP);
    private final Anim swap = new Anim(this, 1, GROUP), pop = new Anim(this, 1, 300);

    Row(Context c, int kind, Fold fold, Node node) {
      super(c, "", null);
      this.kind = kind;
      this.fold = fold;
      this.node = node;
      if (kind == 3) title.setTypeface(regular);
      setOnClickListener(v -> press());
    }

    private void press() {
      if (kind == 1) {
        boolean show = turn.target() == 0;
        if (query.isEmpty()) {
          if (show) open.add(group);
          else open.remove(group);
        }
        turn.to(show ? 1 : 0);
        fold.set(show, true);
        describe();
      } else if (node != null && touch > getWidth() - dp(56)) star(node.key);
      else m.select(node == null ? "" : node.key);
      touch = -1;
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
      if (e.getActionMasked() == MotionEvent.ACTION_DOWN) touch = e.getX();
      return super.onTouchEvent(e);
    }

    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
      super.onInitializeAccessibilityNodeInfo(info);
      info.setSelected(kind != 1 && on.target() == 1);
      if (node != null)
        info.addAction(
            new AccessibilityNodeInfo.AccessibilityAction(
                R.drawable.ic_star, fav ? "Убрать из избранного" : "В избранное"));
    }

    @Override
    public boolean performAccessibilityAction(int action, Bundle args) {
      if (action == R.drawable.ic_star && node != null) {
        star(node.key);
        return true;
      }
      return super.performAccessibilityAction(action, args);
    }

    private void describe() {
      String d = name + (sub.isEmpty() ? "" : ", " + sub) + (right.isEmpty() ? "" : ", " + right);
      if (kind == 1) d += turn.target() == 1 ? ", развёрнуто" : ", свёрнуто";
      describe(d);
    }

    void sync() {
      String n, s, r = "";
      int t = FAINT;
      boolean active, star = false;
      if (kind == 0) {
        n = "Авто — самый быстрый";
        s = "выбирает сервер по задержке и переключает сам";
        boolean auto = selected.isEmpty();
        Node now = auto && Tunnel.active ? node(Tunnel.actualKey) : null;
        String prefix = "сейчас: ";
        if (now == null) {
          List<String> best = Finder.auto.order(byKey.keySet(), System.currentTimeMillis());
          if (!best.isEmpty()) now = node(best.get(0));
          prefix = "будет: ";
        }
        if (now != null) {
          int ms = delay(now.key);
          s =
              prefix
                  + (now.code.isEmpty() ? now.name : now.country)
                  + (ms > 0 ? " · " + ms + " мс" : "");
        }
        active = auto;
      } else if (kind == 1) {
        n = group.equals("LTE") ? "Обход белых списков · LTE" : country(group);
        s = count(fold.list.size());
        int best = 0, dead = 0;
        active = false;
        for (Node x : fold.list) {
          int d = delay(x.key);
          if (d > 0 && (best == 0 || d < best)) best = d;
          if (d < 0) dead++;
          active |= x.key.equals(selected);
        }
        if (best > 0) r = best + " мс";
        else if (dead == fold.list.size()) r = "нет ответа";
        t = tone(best);
      } else {
        n = node.name;
        s =
            kind == 2 && !node.code.isEmpty() && !title(node).equals(node.name)
                ? node.country + " · " + node.proto
                : node.proto;
        int d = delay(node.key);
        r = d > 0 ? d + " мс" : d < 0 ? "нет ответа" : "";
        t = tone(d);
        active = node.key.equals(selected);
        star = stars.contains(node.key);
      }
      on.to(active ? 1 : 0);
      if (n.equals(name) && s.equals(sub) && r.equals(right) && t == rightTone && star == fav)
        return;
      if (!r.equals(right) && isShown()) {
        gone = right;
        goneTone = rightTone;
        swap.jump(0);
        swap.to(1);
      }
      if (star && !fav && isShown()) {
        pop.jump(0);
        pop.to(1);
      }
      name = n;
      sub = s;
      right = r;
      rightTone = t;
      fav = star;
      describe();
      invalidate();
    }

    private String fit(String s, TextPaint p, float width) {
      return TextUtils.ellipsize(s, p, Math.max(0, width), TextUtils.TruncateAt.END).toString();
    }

    @Override
    protected void onDraw(Canvas c) {
      float w = getWidth(), h = getHeight(), cy = h / 2, a = on.get(), p = press.get();
      float in = dp(8), x = in + dp(12), end = w - in - dp(12);
      if (kind == 1) a = 0;
      float squeeze = 1 - .02f * p;
      c.scale(squeeze, squeeze, w / 2, cy);
      rect.set(in, dp(1), w - in, h - dp(1));
      if (a > 0) {
        fill.setColor(fade(SURF_HI, a));
        c.drawRoundRect(rect, dp(10), dp(10), fill);
      }
      if (p > 0) {
        fill.setColor(fade(a > 0 ? 0xff26262c : SURF, p));
        c.drawRoundRect(rect, dp(10), dp(10), fill);
      }

      if (kind == 0) {
        fill.setColor(mix(SURF_HI, 0xff26262c, a));
        c.drawRoundRect(x, cy - dp(13), x + dp(28), cy + dp(13), dp(7), dp(7), fill);
        Ui.icon(c, R.drawable.ic_zap, x + dp(14), cy, 15, TEXT);
        x += dp(40);
        if (a > 0) Ui.icon(c, R.drawable.ic_check, end - dp(8), cy, 16, fade(TEXT, a));
        end -= dp(26);
      } else if (kind == 1) {
        if (group.equals("LTE")) Ui.icon(c, R.drawable.ic_signal, x + dp(14), cy, 18, GREEN);
        else Ui.flag(c, group, x, cy, 28, 21, 1);
        x += dp(40);
        c.save();
        c.rotate(90 * turn.get(), end - dp(8), cy);
        Ui.icon(c, R.drawable.ic_chevron, end - dp(8), cy, 14, FAINT);
        c.restore();
        end -= dp(26);
        float dot = on.get();
        if (dot > 0) {
          fill.setColor(fade(TEXT, dot));
          c.drawCircle(end - dp(3), cy, dp(3), fill);
          end -= dp(14) * dot;
        }
      } else {
        if (kind == 2) {
          Ui.flag(c, node.code, x, cy, 28, 21, 1);
          x += dp(40);
        } else {
          x += dp(14);
          fill.setColor(mix(FOCUS, TEXT, a));
          c.drawCircle(x, cy, dp(2.5f) + dp(1) * a, fill);
          x += dp(26);
        }
        float jump = pop.get();
        Ui.icon(
            c,
            fav ? R.drawable.ic_starfill : R.drawable.ic_star,
            end - dp(8),
            cy,
            17 * (1 + 1.6f * jump * (1 - jump)),
            fav ? AMBER : FOCUS);
        end -= dp(34);
        if (a > 0) {
          Ui.icon(c, R.drawable.ic_check, end - dp(8), cy, 16 * a, fade(TEXT, a));
          end -= dp(24) * a;
        }
      }
      // A new delay rises in while the old one leaves.
      float t = swap.get();
      if (t < 1 && !gone.isEmpty()) {
        TextPaint gp = goneTone == FAINT ? small : value;
        Ui.draw(c, gone, end - gp.measureText(gone), cy - dp(9) * t, gp, fade(goneTone, 1 - t));
      }
      if (!right.isEmpty()) {
        TextPaint rp = rightTone == FAINT ? small : value;
        end -= rp.measureText(right);
        Ui.draw(c, right, end, cy + dp(9) * (1 - t), rp, fade(rightTone, t));
        end -= dp(10);
      }
      float line = kind == 3 ? dp(8) : dp(9);
      int ink = kind == 3 ? mix(0xffc9c9cf, TEXT, a) : TEXT;
      if (sub.isEmpty()) Ui.draw(c, fit(name, title, end - x), x, cy, title, ink);
      else {
        Ui.draw(c, fit(name, title, end - x), x, cy - line, title, ink);
        Ui.draw(c, fit(sub, small, end - x), x, cy + line + dp(1), small, FAINT);
      }
    }
  }
}
