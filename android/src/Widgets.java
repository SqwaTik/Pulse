package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.content.Context;
import android.graphics.*;
import android.text.*;
import android.view.*;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.animation.AnimationUtils;
import android.widget.*;
import java.util.function.IntConsumer;

/** Controls drawn like their desktop counterparts. */
final class Widgets {
  private Widgets() {}

  /** Base for drawn buttons: press animation and accessibility role. */
  abstract static class Tap extends View {
    final Anim press = new Anim(this, 0, PRESS);
    final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    final RectF rect = new RectF();

    Tap(Context c, String description, Runnable action) {
      super(c);
      setContentDescription(description);
      setClickable(true);
      setFocusable(true);
      setDefaultFocusHighlightEnabled(true);
      if (action != null) setOnClickListener(v -> action.run());
    }

    @Override
    protected void drawableStateChanged() {
      super.drawableStateChanged();
      press.to(isPressed() ? 1 : 0);
    }

    @Override
    public CharSequence getAccessibilityClassName() {
      return Button.class.getName();
    }

    void describe(String value) {
      if (!value.contentEquals(getContentDescription())) setContentDescription(value);
    }
  }

  static final class IconButton extends Tap {
    int icon, color = MUTED;
    float size = 18;
    private final Anim badge = new Anim(this, 0, MED), turn = new Anim(this, 1, 450);

    /** Degrees the icon makes when it is tapped. */
    float spin;

    @Override
    public boolean performClick() {
      if (spin != 0) {
        turn.jump(0);
        turn.to(1);
      }
      return super.performClick();
    }

    IconButton(Context c, int icon, String description, Runnable action) {
      super(c, description, action);
      this.icon = icon;
    }

    void set(int icon, int color, String description) {
      this.icon = icon;
      this.color = color;
      describe(description);
      invalidate();
    }

    void badge(boolean on) {
      badge.to(on ? 1 : 0);
    }

    @Override
    protected void onDraw(Canvas c) {
      float p = press.get(), cx = getWidth() / 2f, cy = getHeight() / 2f, r = dp(18);
      rect.set(cx - r, cy - r, cx + r, cy + r);
      fill.setColor(fade(SURF_HI, p));
      c.drawRoundRect(rect, dp(9), dp(9), fill);
      c.save();
      c.rotate(spin * turn.get(), cx, cy);
      Ui.icon(c, icon, cx, cy, size * (1 - .1f * p), mix(color, TEXT, p));
      c.restore();
      float b = badge.get();
      if (b > 0) {
        fill.setColor(GREEN);
        c.drawCircle(cx + dp(9), cy - dp(9), dp(3.5f) * b, fill);
      }
    }
  }

  /** The main button. Light when off, quiet when on, amber sweep while connecting. */
  static final class Connect extends Tap {
    private final Anim busy = new Anim(this, 0, MED), swap = new Anim(this, 1, MED);
    private final TextPaint text = paint(15, semi);
    private String label = "Подключить", before = "";
    private boolean connecting;

    Connect(Context c, Runnable action) {
      super(c, "Подключить", action);
    }

    void set(String label, boolean active, boolean connecting) {
      busy.to(active ? 1 : 0);
      if (!label.equals(this.label)) {
        before = this.label;
        this.label = label;
        describe(label);
        swap.jump(0);
        swap.to(1);
      }
      if (this.connecting != connecting) {
        this.connecting = connecting;
        invalidate();
      }
    }

    @Override
    protected void onDraw(Canvas c) {
      float b = busy.get(), s = dp(3) * press.get(), w = getWidth(), h = getHeight();
      float r = dp(12);
      rect.set(s, s, w - s, h - s);
      fill.setStyle(Paint.Style.FILL);
      fill.setColor(mix(LIGHT, SURF_HI, b));
      c.drawRoundRect(rect, r, r, fill);
      if (b > 0) {
        float half = density / 2;
        rect.inset(half, half);
        fill.setStyle(Paint.Style.STROKE);
        fill.setStrokeWidth(density);
        fill.setColor(fade(BORDER_HI, b));
        c.drawRoundRect(rect, r, r, fill);
        fill.setStyle(Paint.Style.FILL);
      }
      int ink = mix(BG, TEXT, b);
      float t = swap.get();
      if (t < 1) line(c, before, fade(ink, 1 - t), -t);
      line(c, label, fade(ink, t), 1 - t);
      if (connecting) {
        float phase = AnimationUtils.currentAnimationTimeMillis() % 1111 / 1111f;
        float len = w * .3f, x = -len + (w + len) * phase;
        c.save();
        clip.rewind();
        rect.set(s, s, w - s, h - s);
        clip.addRoundRect(rect, r, r, Path.Direction.CW);
        c.clipPath(clip);
        fill.setColor(AMBER);
        c.drawRect(x, h - s - dp(2), x + len, h - s, fill);
        c.restore();
        if (!still()) postInvalidateOnAnimation();
      }
    }

    private final Path clip = new Path();

    private void line(Canvas c, String value, int color, float shift) {
      float w = text.measureText(value), gap = dp(10), icon = dp(18);
      float x = (getWidth() - w - gap - icon) / 2, y = getHeight() / 2f + shift * dp(8);
      Ui.icon(c, R.drawable.ic_power, x + icon / 2, y, 18, color);
      Ui.draw(c, value, x + icon + gap, y, text, color);
    }
  }

  /** Download or upload tile. */
  static final class Stat extends View {
    private final int icon;
    private final String label;
    private final TextPaint small = paint(12, regular), big = paint(20, semi);
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Anim lit = new Anim(this, 0, MED), amount = new Anim(this, 0, 600);

    Stat(Context c, int icon, String label) {
      super(c);
      this.icon = icon;
      this.label = label;
    }

    void set(boolean live, double bytes) {
      lit.to(live ? 1 : 0);
      float kb = Math.round(bytes / 1024);
      if (kb == amount.target() && getContentDescription() != null) return;
      amount.to(kb);
      setContentDescription(label + " " + value(kb) + " " + unit(kb));
    }

    private static String value(float kb) {
      return kb >= 1024
          ? String.format(java.util.Locale.ROOT, "%.1f", kb / 1024)
          : String.valueOf(Math.round(kb));
    }

    private static String unit(float kb) {
      return kb >= 1024 ? "МБ/с" : "КБ/с";
    }

    @Override
    protected void onDraw(Canvas c) {
      float w = getWidth(), h = getHeight(), x = dp(14);
      fill.setColor(SURF);
      c.drawRoundRect(0, 0, w, h, dp(12), dp(12), fill);
      Ui.icon(c, icon, x + dp(7), dp(21), 14, MUTED);
      Ui.draw(c, label, x + dp(20), dp(21), small, MUTED);
      float base = h - dp(23);
      float kb = amount.get();
      String value = value(kb);
      Ui.draw(c, value, x, base, big, mix(FAINT, TEXT, lit.get()));
      Ui.draw(c, unit(kb), x + big.measureText(value) + dp(6), base + dp(2.5f), small, MUTED);
    }
  }

  /** Dot and status text over the server name. */
  static final class Status extends View {
    private final TextPaint text = paint(11.5f, semi);
    private final Paint dot = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Anim change = new Anim(this, 1, MED);
    private int from = MUTED, color = MUTED;
    private String label = "";
    private boolean pulse, halo;

    Status(Context c) {
      super(c);
      text.setLetterSpacing(.05f);
      setAccessibilityLiveRegion(ACCESSIBILITY_LIVE_REGION_NONE);
    }

    void set(String label, int color, boolean pulse, boolean halo) {
      if (color != this.color) {
        from = mix(from, this.color, change.get());
        this.color = color;
        change.jump(0);
        change.to(1);
      }
      if (label.equals(this.label) && pulse == this.pulse && halo == this.halo) return;
      this.label = label;
      this.pulse = pulse;
      this.halo = halo;
      setContentDescription(label);
      invalidate();
    }

    @Override
    protected void onDraw(Canvas c) {
      float cy = getHeight() / 2f, cx = dp(8), t = change.get();
      int tone = mix(from, color, t);
      if (halo) {
        dot.setColor(fade(tone, .18f * t));
        c.drawCircle(cx, cy, dp(8), dot);
      }
      float a = 1;
      if (pulse && !still()) {
        a = .55f + .45f * (float) Math.sin(AnimationUtils.currentAnimationTimeMillis() * .005);
        postInvalidateOnAnimation();
      }
      dot.setColor(fade(tone, a));
      c.drawCircle(cx, cy, dp(4), dot);
      CharSequence line =
          TextUtils.ellipsize(label, text, getWidth() - dp(22), TextUtils.TruncateAt.END);
      Ui.draw(c, line, dp(22), cy + dp(6) * (1 - t), text, fade(tone, .2f + .8f * t));
    }
  }

  /** Small bordered button, optionally with an icon and a progress fill. */
  static final class Pill extends Tap {
    private final TextPaint text = paint(13, semi);
    private final int icon;
    private String label;
    private final Anim progress = new Anim(this, 0, FAST), shown = new Anim(this, 0, MED);
    private final Path clip = new Path();
    int ink = TEXT, surface = SURF_HI, border = BORDER_HI;

    Pill(Context c, int icon, String label, Runnable action) {
      super(c, label, action);
      this.icon = icon;
      this.label = label;
    }

    void primary() {
      ink = BG;
      surface = LIGHT;
      border = 0;
    }

    void danger() {
      ink = RED;
      surface = 0xff3a1f22;
      border = 0;
    }

    void set(String label) {
      if (label.equals(this.label)) return;
      this.label = label;
      describe(label);
      invalidate();
    }

    /** Negative hides the fill. */
    void progress(float value) {
      shown.to(value < 0 ? 0 : 1);
      if (value < 0) return;
      if (value < progress.target()) progress.jump(value);
      else progress.to(value);
    }

    @Override
    protected void onMeasure(int w, int h) {
      float need = text.measureText(label) + dp(icon == 0 ? 28 : 48);
      setMeasuredDimension(resolveSize(Math.round(need), w), resolveSize(dp(38), h));
    }

    @Override
    protected void onDraw(Canvas c) {
      float s = dp(2) * press.get(), w = getWidth(), h = getHeight();
      rect.set(s, s, w - s, h - s);
      fill.setStyle(Paint.Style.FILL);
      int pressed = surface == LIGHT ? 0xffd4d4d8 : mix(surface, 0xffffffff, .06f);
      fill.setColor(mix(surface, pressed, press.get()));
      c.drawRoundRect(rect, dp(10), dp(10), fill);
      float on = shown.get();
      if (on > 0) {
        c.save();
        clip.rewind();
        clip.addRoundRect(rect, dp(10), dp(10), Path.Direction.CW);
        c.clipPath(clip);
        fill.setColor(fade(0xff2f2f38, on));
        c.drawRect(0, 0, w * progress.get(), h, fill);
        c.restore();
      }
      if (border != 0) {
        rect.inset(density / 2, density / 2);
        fill.setStyle(Paint.Style.STROKE);
        fill.setStrokeWidth(density);
        fill.setColor(border);
        c.drawRoundRect(rect, dp(10), dp(10), fill);
      }
      int color = isEnabled() ? ink : fade(ink, .4f);
      float room = w - dp(icon == 0 ? 16 : 36);
      CharSequence line = TextUtils.ellipsize(label, text, room, TextUtils.TruncateAt.END);
      float len = text.measureText(line, 0, line.length());
      float x = (w - len - (icon == 0 ? 0 : dp(22))) / 2;
      if (icon != 0) {
        Ui.icon(c, icon, x + dp(8), h / 2, 16, color);
        x += dp(22);
      }
      Ui.draw(c, line, x, h / 2, text, color);
    }
  }

  static final class Toggle extends View {
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Anim on = new Anim(this, 0, MED);

    Toggle(Context c, boolean value) {
      super(c);
      on.jump(value ? 1 : 0);
      setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
    }

    void set(boolean value) {
      on.to(value ? 1 : 0);
    }

    void jump(boolean value) {
      on.jump(value ? 1 : 0);
    }

    @Override
    protected void onDraw(Canvas c) {
      float t = on.get(), w = getWidth(), h = getHeight();
      fill.setColor(mix(0xff2a2a31, TEXT, t));
      c.drawRoundRect(0, 0, w, h, h / 2, h / 2, fill);
      fill.setColor(mix(MUTED, BG, t));
      // The knob stretches on its way.
      float x = h / 2 + (w - h) * t, r = h / 2 - dp(3), half = r + dp(3) * 4 * t * (1 - t);
      c.drawRoundRect(x - half, h / 2 - r, x + half, h / 2 + r, r, r, fill);
    }
  }

  /** Segmented control with a sliding thumb. */
  static final class Segments extends LinearLayout {
    private final Paint fill = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Anim thumb = new Anim(this, 0, MED);
    private final IntConsumer pick;
    private int selected;

    Segments(Context c, String[] items, int selected, IntConsumer pick) {
      super(c);
      this.pick = pick;
      this.selected = selected;
      thumb.jump(selected);
      setWillNotDraw(false);
      setPadding(dp(3), dp(3), dp(3), dp(3));
      for (int i = 0; i < items.length; i++) {
        int index = i;
        TextView v = label(c, items[i], 13, MUTED, semi);
        v.setGravity(Gravity.CENTER);
        v.setSingleLine();
        v.setEllipsize(TextUtils.TruncateAt.END);
        v.setPadding(dp(4), 0, dp(4), 0);
        v.setOnClickListener(x -> choose(index));
        v.setAccessibilityDelegate(
            new AccessibilityDelegate() {
              @Override
              public void onInitializeAccessibilityNodeInfo(View host, AccessibilityNodeInfo info) {
                super.onInitializeAccessibilityNodeInfo(host, info);
                info.setSelected(index == Segments.this.selected);
              }
            });
        addView(v, new LayoutParams(0, -1, 1));
      }
    }

    void choose(int index) {
      if (index == selected) return;
      selected = index;
      thumb.to(index);
      pick.accept(index);
    }

    @Override
    protected void onDraw(Canvas c) {
      float w = getWidth(), h = getHeight(), pad = dp(3), t = thumb.get();
      fill.setColor(SURF);
      c.drawRoundRect(0, 0, w, h, dp(10), dp(10), fill);
      float cell = (w - pad * 2) / getChildCount(), x = pad + cell * t;
      fill.setColor(0xff26262c);
      c.drawRoundRect(x, pad, x + cell, h - pad, dp(8), dp(8), fill);
      for (int i = 0; i < getChildCount(); i++)
        ((TextView) getChildAt(i)).setTextColor(mix(MUTED, TEXT, Math.max(0, 1 - Math.abs(t - i))));
    }
  }
}
