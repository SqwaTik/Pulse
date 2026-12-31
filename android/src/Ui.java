package io.sqwatik.pulse;

import android.animation.*;
import android.content.*;
import android.graphics.*;
import android.graphics.drawable.*;
import android.os.Build;
import android.text.*;
import android.util.SparseArray;
import android.view.*;
import android.view.animation.AnimationUtils;
import android.widget.*;
import java.util.*;

/** Palette, type and motion shared with the desktop client (desktop/src/ui.rs). */
final class Ui {
  static final int BG = 0xff0a0a0c,
      SIDE = 0xff0e0e11,
      SURF = 0xff141418,
      SURF_HI = 0xff1b1b20,
      BORDER = 0xff1e1e23,
      BORDER_HI = 0xff2a2a31,
      FOCUS = 0xff3a3a42,
      TEXT = 0xfff4f4f5,
      LIGHT = 0xffededef,
      MUTED = 0xff8b8b94,
      FAINT = 0xff6e6e78,
      GREEN = 0xff34d399,
      AMBER = 0xfffbbf24,
      RED = 0xfff87171;
  static final int FAST = 120, MED = 200, GROUP = 220, SLIDE = 280, PRESS = 80;
  static final TimeInterpolator EASE = t -> 1 - (1 - t) * (1 - t) * (1 - t);

  static Typeface regular = Typeface.DEFAULT, semi, bold;
  static float density = 3, font = 3;
  private static android.content.res.Resources res;
  private static final SparseArray<Bitmap> bitmaps = new SparseArray<>();
  private static final Map<String, Integer> flags = new HashMap<>();
  private static final SparseArray<ColorFilter> tints = new SparseArray<>();
  private static final Paint image = new Paint(Paint.FILTER_BITMAP_FLAG | Paint.ANTI_ALIAS_FLAG);
  private static final Path clip = new Path();

  private Ui() {}

  static void init(Context c) {
    res = c.getApplicationContext().getResources();
    density = c.getResources().getDisplayMetrics().density;
    // Rows have fixed heights like on the desktop, so very large system fonts are capped.
    font = density * Math.min(1.3f, c.getResources().getConfiguration().fontScale);
    semi =
        Build.VERSION.SDK_INT >= 28
            ? Typeface.create(Typeface.DEFAULT, 600, false)
            : Typeface.create("sans-serif-medium", Typeface.NORMAL);
    bold =
        Build.VERSION.SDK_INT >= 28
            ? Typeface.create(Typeface.DEFAULT, 700, false)
            : Typeface.DEFAULT_BOLD;
  }

  static int dp(float n) {
    return Math.round(n * density);
  }

  static int mix(int a, int b, float t) {
    int out = 0;
    for (int s = 0; s < 32; s += 8) {
      int x = a >>> s & 255, y = b >>> s & 255;
      out |= Math.round(x + (y - x) * t) << s;
    }
    return out;
  }

  static int fade(int color, float alpha) {
    return color & 0xffffff | Math.round((color >>> 24) * Math.max(0, Math.min(1, alpha))) << 24;
  }

  static TextPaint paint(float size, Typeface face) {
    TextPaint p = new TextPaint(Paint.ANTI_ALIAS_FLAG | Paint.SUBPIXEL_TEXT_FLAG);
    p.setTextSize(size * font);
    p.setTypeface(face);
    return p;
  }

  /** Draws text centred vertically on cy. */
  static void draw(Canvas c, CharSequence text, float x, float cy, Paint p, int color) {
    p.setColor(color);
    c.drawText(text, 0, text.length(), x, cy - (p.ascent() + p.descent()) / 2, p);
  }

  static Bitmap bitmap(int id) {
    Bitmap b = bitmaps.get(id);
    if (b == null) {
      BitmapFactory.Options o = new BitmapFactory.Options();
      o.inScaled = false;
      b = BitmapFactory.decodeResource(res, id, o);
      bitmaps.put(id, b);
    }
    return b;
  }

  static void icon(Canvas c, int id, float cx, float cy, float size, int color) {
    ColorFilter tint = tints.get(color | 0xff000000);
    if (tint == null) {
      if (tints.size() > 64) tints.clear();
      tint = new PorterDuffColorFilter(color | 0xff000000, PorterDuff.Mode.SRC_IN);
      tints.put(color | 0xff000000, tint);
    }
    float r = size * density / 2;
    image.setColorFilter(tint);
    image.setAlpha(color >>> 24);
    c.drawBitmap(bitmap(id), null, new RectF(cx - r, cy - r, cx + r, cy + r), image);
  }

  /** Draws the flag, or a globe when the country is unknown. */
  static void flag(Canvas c, String country, float x, float cy, float w, float h, float alpha) {
    String code = country.toLowerCase(Locale.ROOT);
    Integer id = flags.get(code);
    if (id == null) {
      id =
          code.matches("[a-z]{2}")
              ? res.getIdentifier("flag_" + code, "drawable", "io.sqwatik.pulse")
              : 0;
      flags.put(code, id);
    }
    if (id == 0) {
      icon(c, R.drawable.ic_globe, x + w * density / 2, cy, h, fade(MUTED, alpha));
      return;
    }
    RectF r = new RectF(x, cy - h * density / 2, x + w * density, cy + h * density / 2);
    clip.rewind();
    clip.addRoundRect(r, dp(3), dp(3), Path.Direction.CW);
    c.save();
    c.clipPath(clip);
    image.setColorFilter(null);
    image.setAlpha(Math.round(255 * alpha));
    c.drawBitmap(bitmap(id), null, r, image);
    c.restore();
  }

  static GradientDrawable shape(int fill, int border, float radius) {
    GradientDrawable d = new GradientDrawable();
    d.setColor(fill);
    d.setCornerRadius(dp(radius));
    if (border != 0) d.setStroke(Math.max(1, dp(1)), border);
    return d;
  }

  /** Surface that lightens while it is pressed. */
  static Drawable box(int fill, int pressed, int border, float radius) {
    StateListDrawable d = new StateListDrawable();
    d.setEnterFadeDuration(PRESS);
    d.setExitFadeDuration(FAST);
    d.addState(new int[] {android.R.attr.state_pressed}, shape(pressed, border, radius));
    d.addState(new int[] {android.R.attr.state_focused}, shape(pressed, FOCUS, radius));
    d.addState(new int[] {}, shape(fill, border, radius));
    return d;
  }

  static TextView label(Context c, CharSequence value, float size, int color, Typeface face) {
    TextView v = new TextView(c);
    v.setText(value);
    v.setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, size * font);
    v.setTextColor(color);
    v.setTypeface(face);
    v.setIncludeFontPadding(false);
    return v;
  }

  static LinearLayout column(Context c) {
    LinearLayout v = new LinearLayout(c);
    v.setOrientation(LinearLayout.VERTICAL);
    return v;
  }

  static LinearLayout row(Context c) {
    LinearLayout v = new LinearLayout(c);
    v.setGravity(Gravity.CENTER_VERTICAL);
    return v;
  }

  /** Adds a full-width child; height is in dp or a LayoutParams constant. */
  static <T extends View> T add(LinearLayout parent, T v, float height, float top) {
    LinearLayout.LayoutParams p =
        new LinearLayout.LayoutParams(-1, height < 0 ? (int) height : dp(height));
    p.topMargin = dp(top);
    parent.addView(v, p);
    return v;
  }

  static boolean still() {
    return !ValueAnimator.areAnimatorsEnabled();
  }

  /** Stops the entrance of a view that is about to be reused. */
  static void settle(View v) {
    v.animate().cancel();
    v.animate().setStartDelay(0);
    v.setTranslationY(0);
    v.setAlpha(1);
  }

  /** The first children appear one after another; the rest are below the screen anyway. */
  static void cascade(ViewGroup list, int count, int step) {
    if (still()) return;
    int n = Math.min(count, list.getChildCount());
    for (int i = 0; i < n; i++) {
      View v = list.getChildAt(i);
      settle(v);
      v.setAlpha(0);
      v.setTranslationY(dp(14));
      v.animate()
          .alpha(1)
          .translationY(0)
          .setStartDelay(i * (long) step)
          .setDuration(GROUP)
          .setInterpolator(EASE)
          .withEndAction(() -> v.animate().setStartDelay(0))
          .start();
    }
  }

  /** Shrinks a view a little while it is pressed. */
  static <T extends View> T springy(T v) {
    StateListAnimator s = new StateListAnimator();
    s.addState(new int[] {android.R.attr.state_pressed}, scale(.97f, PRESS));
    s.addState(new int[] {}, scale(1, MED));
    v.setStateListAnimator(s);
    return v;
  }

  private static Animator scale(float to, int ms) {
    ObjectAnimator a =
        ObjectAnimator.ofPropertyValuesHolder(
            (Object) null,
            PropertyValuesHolder.ofFloat(View.SCALE_X, to),
            PropertyValuesHolder.ofFloat(View.SCALE_Y, to));
    a.setDuration(ms).setInterpolator(EASE);
    return a;
  }

  /** Fade and rise used for new content. */
  static void rise(View v, int ms) {
    settle(v);
    v.setAlpha(0);
    v.setTranslationY(dp(10));
    v.animate().alpha(1).translationY(0).setDuration(ms).setInterpolator(EASE).start();
  }

  /** A value that eases to its target and redraws its view only while it is moving. */
  static final class Anim {
    private final View view;
    private float from, to;
    private long start;
    private final int ms;

    Anim(View view, float value, int ms) {
      this.view = view;
      this.ms = ms;
      from = to = value;
    }

    void to(float target) {
      if (target == to) return;
      from = still() ? target : get();
      to = target;
      start = AnimationUtils.currentAnimationTimeMillis();
      view.postInvalidateOnAnimation();
    }

    void jump(float value) {
      from = to = value;
      view.postInvalidateOnAnimation();
    }

    float target() {
      return to;
    }

    boolean moving() {
      return from != to && AnimationUtils.currentAnimationTimeMillis() - start < ms;
    }

    float get() {
      if (from == to) return to;
      float t = (AnimationUtils.currentAnimationTimeMillis() - start) / (float) ms;
      if (t >= 1) return from = to;
      view.postInvalidateOnAnimation();
      return from + (to - from) * EASE.getInterpolation(Math.max(0, t));
    }
  }
}
