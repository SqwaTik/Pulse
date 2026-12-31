package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.content.Context;
import android.graphics.*;
import android.net.TrafficStats;
import android.os.SystemClock;
import android.text.*;
import android.view.*;
import android.view.animation.AnimationUtils;
import android.widget.*;
import java.util.*;

/** Top bar and connection panel. On wide screens the server list stands beside it. */
final class Home extends FrameLayout {
  private final Main m;
  private final Backdrop backdrop;
  private final Bar bar;
  private final Widgets.IconButton gear;
  private final Widgets.Pill update;
  private final Widgets.Status status;
  private final Title title;
  private final Widgets.Connect connect;
  private final Widgets.Stat down, up;
  private final TextView notice;
  private final Card card;
  private final LinearLayout all, panel, split;
  private long lastTime, lastRx, lastTx;
  private String hint = "";
  final boolean wide;

  Home(Main m) {
    super(m);
    this.m = m;
    wide = m.getResources().getConfiguration().screenWidthDp >= 720;
    backdrop = new Backdrop(m);
    addView(backdrop, new LayoutParams(-1, -1));

    all = column(m);
    LinearLayout top = row(m);
    top.setPadding(dp(20), 0, dp(8), 0);
    bar = new Bar(m);
    top.addView(bar, new LinearLayout.LayoutParams(0, -1, 1));
    update = new Widgets.Pill(m, R.drawable.ic_down, "Обновить", m::showRelease);
    update.ink = GREEN;
    update.setVisibility(GONE);
    top.addView(update, -2, dp(36));
    gear = new Widgets.IconButton(m, R.drawable.ic_settings, "Настройки", () -> m.settings.open(0));
    gear.spin = 90;
    top.addView(gear, dp(48), dp(48));
    add(all, top, 56, 0);
    split = new LinearLayout(m);
    all.addView(split, new LinearLayout.LayoutParams(-1, 0, 1));
    addView(all, new LayoutParams(-1, -1));

    ScrollView scroll = new ScrollView(m);
    scroll.setFillViewport(true);
    FrameLayout center = new FrameLayout(m);
    scroll.addView(center, new ScrollView.LayoutParams(-1, -1));
    panel =
        new LinearLayout(m) {
          @Override
          protected void onMeasure(int w, int h) {
            int max = dp(440);
            if (MeasureSpec.getSize(w) > max)
              w = MeasureSpec.makeMeasureSpec(max, MeasureSpec.EXACTLY);
            super.onMeasure(w, h);
          }
        };
    panel.setOrientation(LinearLayout.VERTICAL);
    center.addView(panel, new LayoutParams(-1, -1, Gravity.CENTER_HORIZONTAL));
    split.addView(scroll, new LinearLayout.LayoutParams(0, -1, 1));
    panel.setPadding(dp(20), dp(8), dp(20), dp(16));

    gap(.8f);
    status = add(panel, new Widgets.Status(m), 20, 0);
    title = add(panel, new Title(m), 82, 4);
    connect = add(panel, new Widgets.Connect(m, m::toggle), 56, 18);
    LinearLayout stats = new LinearLayout(m);
    down = new Widgets.Stat(m, R.drawable.ic_down, "Загрузка");
    up = new Widgets.Stat(m, R.drawable.ic_up, "Отдача");
    stats.addView(down, new LinearLayout.LayoutParams(0, -1, 1));
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, -1, 1);
    p.leftMargin = dp(12);
    stats.addView(up, p);
    add(panel, stats, 74, 14);
    notice = label(m, "", 12.5f, AMBER, regular);
    notice.setMinLines(2);
    notice.setMaxLines(3);
    notice.setAccessibilityLiveRegion(ACCESSIBILITY_LIVE_REGION_POLITE);
    add(panel, notice, LinearLayout.LayoutParams.WRAP_CONTENT, 12);
    gap(1);
    card = add(panel, new Card(m), 72, 8);
  }

  /** Puts the list on the left on tablets and in landscape on large phones. */
  void attach(Servers list) {
    if (!wide) return;
    LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(dp(360), -1);
    p.leftMargin = dp(8);
    p.bottomMargin = dp(8);
    list.setBackground(shape(SIDE, BORDER, 12));
    list.setPadding(0, dp(6), 0, 0);
    split.addView(list, 0, p);
  }

  /** System bars move the content only; the backdrop stays edge to edge. */
  @Override
  public void setPadding(int left, int top, int right, int bottom) {
    all.setPadding(left, top, right, bottom);
    backdrop.invalidate();
  }

  /** First appearance after a cold start. */
  void enter() {
    cascade(panel, panel.getChildCount(), 30);
  }

  private void gap(float weight) {
    panel.addView(new Space(m), new LinearLayout.LayoutParams(-1, 0, weight));
  }

  void hint(String value) {
    hint = value;
    update();
  }

  void badge(String label) {
    boolean show = label != null;
    if (show && update.getVisibility() != VISIBLE) rise(update, MED);
    update.setVisibility(show ? VISIBLE : GONE);
  }

  void update() {
    long now = SystemClock.elapsedRealtime(), since = Tunnel.since;
    boolean live = since != 0, busy = Tunnel.active;
    String state = Tunnel.status;
    boolean error = !busy && state.startsWith("Ошибка");
    long s = live ? (now - since) / 1000 : 0;
    String line =
        live
            ? String.format(
                Locale.ROOT, "ЗАЩИЩЕНО  ·  %02d:%02d:%02d", s / 3600, s / 60 % 60, s % 60)
            : busy ? state.toUpperCase(new Locale("ru")) : error ? "ОШИБКА" : "НЕ ПОДКЛЮЧЕНО";
    status.set(line, live ? GREEN : busy ? AMBER : error ? RED : MUTED, busy && !live, live);
    connect.set(live ? "Отключить" : busy ? "Отменить" : "Подключить", busy, busy && !live);
    backdrop.set(
        live ? GREEN : busy ? AMBER : error ? RED : 0xffffffff,
        live || busy || error,
        busy && !live);
    if (!busy) hint = "";
    String note = error ? state : hint;
    if (!note.contentEquals(notice.getText())) {
      notice.setText(note);
      notice.setTextColor(error ? RED : AMBER);
      if (!note.isEmpty()) rise(notice, MED);
    }

    Servers list = m.servers;
    String selected = m.prefs.getString("selected", "");
    boolean auto = selected.isEmpty();
    Servers.Node node = list.node(auto && busy ? Tunnel.actualKey : selected);
    int count = list.size();
    if (count == 0)
      title.set(
          m.loading ? "Загрузка серверов…" : "Нет серверов",
          m.loading ? "" : "Добавьте подписку или ключ сервера",
          null,
          R.drawable.ic_globe);
    else {
      List<String> meta = new ArrayList<>();
      if (node != null) {
        meta.add(node.proto);
        int ms = Servers.delay(node.key);
        if (ms > 0) meta.add(ms + " мс");
        meta.add("TUN");
        if (auto) meta.add("автовыбор");
      } else {
        meta.add("Автовыбор");
        meta.add(Servers.count(count));
      }
      title.set(
          node == null ? "Самый быстрый" : Servers.title(node),
          String.join("  ·  ", meta),
          node == null ? null : node.code,
          node == null ? R.drawable.ic_zap : 0);
    }
    bar.set(count, m.loading);
    card.set(count, m.loading);

    if (lastTime == 0 || now - lastTime >= 950) {
      int uid = android.os.Process.myUid();
      long rx = TrafficStats.getUidRxBytes(uid), tx = TrafficStats.getUidTxBytes(uid);
      double sec = Math.max(1, now - lastTime) / 1000.0;
      boolean known = live && lastTime != 0;
      down.set(live, known ? Math.max(0, rx - lastRx) / sec : 0);
      up.set(live, known ? Math.max(0, tx - lastTx) / sec : 0);
      lastTime = now;
      lastRx = rx;
      lastTx = tx;
    }
  }

  /** Dark pattern and a soft light whose colour follows the connection state. */
  private final class Backdrop extends View {
    private final Paint tile = new Paint(Paint.FILTER_BITMAP_FLAG), light = new Paint();
    private final Anim lit = new Anim(this, 0, 600), blend = new Anim(this, 1, 600);
    private final Anim wave = new Anim(this, 1, 1400);
    private final Paint ring = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Matrix matrix = new Matrix();
    private int from = 0xffffffff, tone = 0xffffffff, shaded;
    private RadialGradient glow;
    private boolean breathe;

    Backdrop(Context c) {
      super(c);
      BitmapShader s =
          new BitmapShader(
              Ui.bitmap(R.drawable.pattern), Shader.TileMode.REPEAT, Shader.TileMode.REPEAT);
      matrix.setScale(density / 3, density / 3);
      s.setLocalMatrix(matrix);
      tile.setShader(s);
      tile.setAlpha(11);
      ring.setStyle(Paint.Style.STROKE);
    }

    void set(int color, boolean on, boolean breathe) {
      if (color != tone) {
        from = mix(from, tone, blend.get());
        tone = color;
        if (color == GREEN && isLaidOut()) {
          wave.jump(0);
          wave.to(1);
        }
        blend.jump(0);
        blend.to(1);
      }
      lit.to(on ? 1 : 0);
      if (this.breathe != breathe) {
        this.breathe = breathe;
        invalidate();
      }
    }

    @Override
    protected void onDraw(Canvas c) {
      float w = getWidth(), h = getHeight();
      c.drawRect(0, 0, w, h, tile);
      int color = mix(from, tone, blend.get());
      if (glow == null || color != shaded) {
        shaded = color;
        glow =
            new RadialGradient(
                0,
                0,
                1,
                new int[] {color, fade(color, .42f), fade(color, .12f), fade(color, 0)},
                new float[] {0, .45f, .75f, 1},
                Shader.TileMode.CLAMP);
      }
      float content = Math.min(panel.getWidth(), dp(440)), r = content * 1.05f;
      float cx = wide ? w - (w - dp(368)) / 2 : w / 2;
      matrix.setScale(r, r * .78f);
      float cy = connect.getTop() + dp(56) + all.getPaddingTop();
      matrix.postTranslate(cx, cy);
      glow.setLocalMatrix(matrix);
      light.setShader(glow);
      float a = .04f + .08f * lit.get();
      if (breathe && !still()) {
        a *= .7f + .3f * (float) Math.sin(AnimationUtils.currentAnimationTimeMillis() * .003);
        postInvalidateOnAnimation();
      }
      light.setAlpha(Math.round(a * 255));
      c.drawRect(0, 0, w, h, light);
      // Two rings run out from the button when the connection is confirmed.
      float t = wave.get();
      for (int i = 0; i < 2 && t < 1; i++) {
        float part = Math.max(0, (t - i * .25f) / (1 - i * .25f));
        if (part == 0) continue;
        ring.setStrokeWidth(dp(2) + dp(10) * (1 - part));
        ring.setColor(fade(GREEN, .28f * (1 - part)));
        c.drawCircle(cx, cy + dp(28), dp(40) + r * part, ring);
      }
    }
  }

  private static final class Bar extends View {
    private final TextPaint name = paint(17, bold), small = paint(12, regular);
    private final Paint arc = new Paint(Paint.ANTI_ALIAS_FLAG);
    private int count;
    private final Anim busy = new Anim(this, 0, MED);

    Bar(Context c) {
      super(c);
      arc.setStyle(Paint.Style.STROKE);
      arc.setStrokeCap(Paint.Cap.ROUND);
      arc.setStrokeWidth(dp(1.8f));
      setContentDescription("Pulse");
    }

    void set(int count, boolean loading) {
      busy.to(loading ? 1 : 0);
      if (count == this.count) return;
      this.count = count;
      invalidate();
    }

    @Override
    protected void onDraw(Canvas c) {
      float cy = getHeight() / 2f, x = dp(32), b = busy.get();
      c.drawBitmap(
          Ui.bitmap(R.drawable.logo), null, new RectF(0, cy - dp(11), dp(22), cy + dp(11)), LOGO);
      Ui.draw(c, "pulse", x, cy - dp(1), name, TEXT);
      x += name.measureText("pulse") + dp(12);
      if (count > 0 && b < 1)
        Ui.draw(c, String.valueOf(count), x, cy + dp(1), small, fade(FAINT, 1 - b));
      if (b > 0) {
        arc.setColor(fade(MUTED, b));
        float turn = AnimationUtils.currentAnimationTimeMillis() % 900 * .4f;
        c.drawArc(x, cy - dp(6), x + dp(12), cy + dp(6), turn, 260, false, arc);
        if (!still()) postInvalidateOnAnimation();
      }
    }

    private static final Paint LOGO = new Paint(Paint.FILTER_BITMAP_FLAG);
  }

  /** Server name with its flag; opens the list. A new name rises in while the old one fades. */
  private final class Title extends Widgets.Tap {
    private final TextPaint big = paint(26, bold), meta = paint(13.5f, regular);
    private final Anim swap = new Anim(this, 1, MED);
    private String name = "", sub = "", code, oldName = "", oldCode;
    private int icon, oldIcon;

    Title(Context c) {
      super(c, "", () -> m.openServers());
    }

    void set(String name, String sub, String code, int icon) {
      if (!name.equals(this.name)) {
        oldName = this.name;
        oldCode = this.code;
        oldIcon = this.icon;
        this.name = name;
        this.code = code;
        this.icon = icon;
        swap.jump(oldName.isEmpty() ? 1 : 0);
        swap.to(1);
      }
      if (!sub.equals(this.sub)) {
        this.sub = sub;
        invalidate();
      }
      describe(name + ", " + sub + (wide ? "" : ". Выбрать сервер"));
    }

    @Override
    protected void onDraw(Canvas c) {
      float t = swap.get(), a = 1 - .35f * press.get();
      if (t < 1) line(c, oldName, oldCode, oldIcon, (1 - t) * a, -dp(8) * t);
      line(c, name, code, icon, t * a, dp(8) * (1 - t));
      CharSequence s = TextUtils.ellipsize(sub, meta, getWidth(), TextUtils.TruncateAt.END);
      Ui.draw(c, s, 0, getHeight() - dp(14), meta, fade(MUTED, a));
      if (!wide && !name.isEmpty())
        Ui.icon(c, R.drawable.ic_chevron, getWidth() - dp(10), dp(28), 18, fade(MUTED, a));
    }

    private void line(Canvas c, String text, String code, int icon, float alpha, float dy) {
      float x = 0, cy = dp(28) + dy;
      if (icon != 0) {
        Ui.icon(c, icon, dp(14), cy, 28, fade(TEXT, alpha));
        x = dp(40);
      } else if (code != null) {
        Ui.flag(c, code, 0, cy, 36, 27, alpha);
        x = dp(48);
      }
      float room = getWidth() - x - (wide ? 0 : dp(28));
      // Long names shrink before they are cut.
      big.setTextSize(26 * font);
      float need = big.measureText(text);
      if (need > room) big.setTextSize(Math.max(19 * font, 26 * font * room / need));
      CharSequence s = TextUtils.ellipsize(text, big, room, TextUtils.TruncateAt.END);
      Ui.draw(c, s, x, cy, big, fade(TEXT, alpha));
    }
  }

  /** Subscription card with a refresh button. */
  private final class Card extends FrameLayout {
    private final TextView head, sub;
    private final Widgets.IconButton refresh;
    private boolean loading;

    Card(Context c) {
      super(c);
      setBackground(box(0x660e0e11, SURF, BORDER_HI, 12));
      springy(this);
      setOnClickListener(v -> m.subscription());
      LinearLayout texts = column(c);
      texts.setGravity(Gravity.CENTER_VERTICAL);
      texts.setPadding(dp(16), 0, dp(60), 0);
      head = label(c, "", 14, TEXT, semi);
      sub = label(c, "", 12.5f, MUTED, regular);
      sub.setPadding(0, dp(6), 0, 0);
      texts.addView(head);
      texts.addView(sub);
      addView(texts, new LayoutParams(-1, -1));
      refresh = new Widgets.IconButton(c, R.drawable.ic_refresh, "Обновить подписки", m::refresh);
      LayoutParams p = new LayoutParams(dp(48), dp(48), Gravity.END | Gravity.CENTER_VERTICAL);
      p.rightMargin = dp(8);
      addView(refresh, p);
    }

    void set(int count, boolean loading) {
      String a = count == 0 ? "Добавить подписку" : "Подписка";
      String b =
          loading ? "Обновление…" : count == 0 ? "HTTPS-ссылка или ключ" : Servers.count(count);
      if (!a.contentEquals(head.getText())) head.setText(a);
      if (!b.contentEquals(sub.getText())) sub.setText(b);
      refresh.setVisibility(count == 0 ? GONE : VISIBLE);
      if (loading == this.loading) return;
      this.loading = loading;
      if (loading) spin();
    }

    private void spin() {
      refresh
          .animate()
          .rotationBy(360)
          .setDuration(900)
          .setInterpolator(new android.view.animation.LinearInterpolator())
          .withEndAction(
              () -> {
                if (loading && !still()) spin();
                else refresh.setRotation(0);
              })
          .start();
    }
  }
}
