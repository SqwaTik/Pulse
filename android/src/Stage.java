package io.sqwatik.pulse;

import static io.sqwatik.pulse.Ui.*;

import android.animation.*;
import android.app.Activity;
import android.graphics.*;
import android.os.Build;
import android.text.*;
import android.view.*;
import android.view.inputmethod.InputMethodManager;
import android.widget.*;
import java.util.*;

/** Hosts the home screen with pages, sheets and toasts above it, and animates between them. */
final class Stage extends FrameLayout {
  private final List<Layer> layers = new ArrayList<>();
  private final Activity activity;
  private final TextView toast;
  private final Rect insets = new Rect();
  private View home;
  private Object back;

  Stage(Activity a) {
    super(a);
    activity = a;
    setBackgroundColor(BG);
    toast = label(a, "", 13, TEXT, semi);
    toast.setPadding(dp(18), dp(12), dp(18), dp(12));
    toast.setGravity(Gravity.CENTER);
    toast.setBackground(shape(0xff1c1c21, BORDER_HI, 20));
    toast.setVisibility(GONE);
    toast.setAccessibilityLiveRegion(ACCESSIBILITY_LIVE_REGION_POLITE);
    toast.setElevation(dp(8));
    addView(toast, new LayoutParams(-2, -2, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL));
  }

  void home(View v) {
    home = v;
    addView(v, 0, new LayoutParams(-1, -1));
  }

  @Override
  public WindowInsets onApplyWindowInsets(WindowInsets i) {
    insets.set(
        i.getSystemWindowInsetLeft(),
        i.getSystemWindowInsetTop(),
        i.getSystemWindowInsetRight(),
        i.getSystemWindowInsetBottom());
    if (Build.VERSION.SDK_INT >= 28 && i.getDisplayCutout() != null) {
      DisplayCutout c = i.getDisplayCutout();
      insets.left = Math.max(insets.left, c.getSafeInsetLeft());
      insets.top = Math.max(insets.top, c.getSafeInsetTop());
      insets.right = Math.max(insets.right, c.getSafeInsetRight());
      insets.bottom = Math.max(insets.bottom, c.getSafeInsetBottom());
    }
    place(home);
    for (Layer l : layers) l.place();
    ((LayoutParams) toast.getLayoutParams()).setMargins(dp(20), 0, dp(20), insets.bottom + dp(20));
    toast.requestLayout();
    return i;
  }

  private void place(View v) {
    if (v != null) v.setPadding(insets.left, insets.top, insets.right, insets.bottom);
  }

  boolean covered() {
    return !layers.isEmpty();
  }

  /** Opens a full-screen page: slides in from the right while the one below moves aside. */
  Layer page(View content, Runnable onClose) {
    return open(new Layer(content, false, onClose));
  }

  private Layer open(Layer l) {
    keyboard(false, null);
    layers.add(l);
    addView(l, indexOfChild(toast), new LayoutParams(-1, -1));
    l.place();
    l.show();
    reachable();
    backHandler();
    return l;
  }

  boolean back() {
    if (layers.isEmpty()) return false;
    Layer top = layers.get(layers.size() - 1);
    if (!top.locked) top.close();
    return true;
  }

  /** Only the top layer can be reached by TalkBack. */
  private void reachable() {
    int n = layers.size();
    if (home != null)
      home.setImportantForAccessibility(
          n == 0
              ? IMPORTANT_FOR_ACCESSIBILITY_AUTO
              : IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
    for (int i = 0; i < n; i++)
      layers
          .get(i)
          .setImportantForAccessibility(
              i == n - 1
                  ? IMPORTANT_FOR_ACCESSIBILITY_AUTO
                  : IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
  }

  private void backHandler() {
    if (Build.VERSION.SDK_INT < 33) return;
    android.window.OnBackInvokedDispatcher d = activity.getOnBackInvokedDispatcher();
    if (covered() && back == null) {
      android.window.OnBackInvokedCallback c = this::back;
      d.registerOnBackInvokedCallback(android.window.OnBackInvokedDispatcher.PRIORITY_DEFAULT, c);
      back = c;
    } else if (!covered() && back != null) {
      d.unregisterOnBackInvokedCallback((android.window.OnBackInvokedCallback) back);
      back = null;
    }
  }

  void keyboard(boolean show, View field) {
    InputMethodManager im = activity.getSystemService(InputMethodManager.class);
    if (show) {
      field.requestFocus();
      field.postDelayed(() -> im.showSoftInput(field, 0), MED);
    } else {
      View f = activity.getCurrentFocus();
      if (f == null) return;
      im.hideSoftInputFromWindow(f.getWindowToken(), 0);
      f.clearFocus();
    }
  }

  private final Runnable hide =
      () ->
          toast()
              .alpha(0)
              .translationY(dp(10))
              .setDuration(MED)
              .withEndAction(() -> gone())
              .start();

  private ViewPropertyAnimator toast() {
    return toast.animate().setInterpolator(EASE);
  }

  private void gone() {
    toast.setVisibility(GONE);
  }

  void note(String text) {
    removeCallbacks(hide);
    toast.setText(text);
    if (toast.getVisibility() != VISIBLE) {
      toast.setAlpha(0);
      toast.setTranslationY(dp(10));
      toast.setVisibility(VISIBLE);
    }
    toast().alpha(1).translationY(0).setDuration(MED).withEndAction(null).start();
    postDelayed(hide, 2200 + text.length() * 25L);
  }

  final class Layer extends FrameLayout {
    final View content;
    private final boolean sheet;
    private final Runnable onClose;
    private final int slop = ViewConfiguration.get(activity).getScaledTouchSlop();
    private boolean closing;
    boolean locked;

    /** Scrolling part and handle of a sheet, which can be pulled down with a finger. */
    private ScrollView scroll;

    private View grip;
    private VelocityTracker speed;
    private float downX, downY, base;
    private boolean pullable, pulling;

    Layer(View content, boolean sheet, Runnable onClose) {
      super(activity);
      this.content = content;
      this.sheet = sheet;
      this.onClose = onClose;
      setClickable(true);
      if (sheet) {
        setClipToPadding(false); // The scrim also covers the status bar.
        View scrim = new View(activity);
        scrim.setBackgroundColor(0x99000000);
        scrim.setOnClickListener(
            v -> {
              if (!locked) close();
            });
        scrim.setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_NO);
        addView(scrim, new LayoutParams(-1, -1));
        LayoutParams p = new LayoutParams(-1, -2, Gravity.BOTTOM | Gravity.CENTER_HORIZONTAL);
        addView(content, p);
      } else {
        setBackgroundColor(BG);
        addView(content, new LayoutParams(-1, -1));
      }
    }

    @Override
    protected void onMeasure(int w, int h) {
      // Lists and forms stay readable on tablets.
      int max = dp(sheet ? 480 : 620);
      int width = MeasureSpec.getSize(w);
      LayoutParams p = (LayoutParams) content.getLayoutParams();
      p.width = width - (sheet ? 0 : getPaddingLeft() + getPaddingRight()) > max ? max : -1;
      p.gravity = (sheet ? Gravity.BOTTOM : Gravity.TOP) | Gravity.CENTER_HORIZONTAL;
      super.onMeasure(w, h);
    }

    void place() {
      if (!sheet) Stage.this.place(this);
      else {
        setPadding(0, insets.top + dp(24), 0, 0);
        ((LayoutParams) getChildAt(0).getLayoutParams()).topMargin = -insets.top - dp(24);
        content.setPadding(dp(20), dp(10), dp(20), insets.bottom + dp(18));
      }
    }

    void show() {
      View under = below(this);
      if (sheet) {
        getChildAt(0).setAlpha(0);
        content.setVisibility(INVISIBLE);
        // The height is known only after the first layout.
        getViewTreeObserver()
            .addOnPreDrawListener(
                new ViewTreeObserver.OnPreDrawListener() {
                  @Override
                  public boolean onPreDraw() {
                    getViewTreeObserver().removeOnPreDrawListener(this);
                    content.setVisibility(VISIBLE);
                    if (closing) return true;
                    content.setTranslationY(content.getHeight());
                    settle(SLIDE);
                    return true;
                  }
                });
        return;
      }
      if (under != null)
        under
            .animate()
            .translationX(-dp(36))
            .setDuration(SLIDE)
            .setInterpolator(EASE)
            .withLayer()
            .start();
      setAlpha(0);
      setTranslationX(dp(72));
      animate()
          .alpha(1)
          .translationX(0)
          .setDuration(SLIDE)
          .setInterpolator(EASE)
          .withLayer()
          .withEndAction(
              () -> {
                // Nothing behind an opaque page needs to be drawn.
                if (!closing && under != null) under.setVisibility(INVISIBLE);
              })
          .start();
    }

    /** Brings the sheet back to its place from wherever the finger left it. */
    private void settle(int ms) {
      getChildAt(0).animate().alpha(1).setDuration(ms).setInterpolator(EASE).start();
      content.animate().translationY(0).setDuration(ms).setInterpolator(EASE).start();
    }

    @Override
    public boolean onInterceptTouchEvent(MotionEvent e) {
      if (!sheet || scroll == null) return false;
      switch (e.getActionMasked()) {
        case MotionEvent.ACTION_DOWN:
          downX = e.getX();
          downY = e.getY();
          float y = downY - content.getY();
          boolean text = y >= scroll.getTop() && y < scroll.getBottom();
          pullable = !text || scroll.getScrollY() == 0;
          pulling = false;
          track(e, true);
          return false;
        case MotionEvent.ACTION_MOVE:
          track(e, false);
          float dy = e.getY() - downY;
          if (!pullable || Math.abs(dy) <= slop && Math.abs(e.getX() - downX) <= slop) return false;
          // The first direction decides: scrolling, sideways moves and text selection stay as is.
          boolean held =
              e.getEventTime() - e.getDownTime() > ViewConfiguration.getLongPressTimeout()
                  && downY - content.getY() >= scroll.getTop();
          pullable = false;
          if (dy <= Math.abs(e.getX() - downX) || held) return false;
          pulling = true;
          content.animate().cancel();
          getChildAt(0).animate().cancel();
          base = content.getTranslationY();
          downY = e.getY();
          grip.animate().scaleX(1.35f).alpha(1).setDuration(FAST).start();
          return true;
        default:
          return false;
      }
    }

    private void track(MotionEvent e, boolean fresh) {
      if (speed == null) speed = VelocityTracker.obtain();
      if (fresh) speed.clear();
      speed.addMovement(e);
    }

    @Override
    public boolean onTouchEvent(MotionEvent e) {
      if (!pulling) return super.onTouchEvent(e);
      track(e, false);
      switch (e.getActionMasked()) {
        case MotionEvent.ACTION_MOVE:
          float y = Math.max(0, base + e.getY() - downY);
          // A sheet that must stay open gives way a little and returns.
          if (locked) y = dp(56) * (1 - 1 / (1 + y / dp(160)));
          content.setTranslationY(y);
          getChildAt(0).setAlpha(1 - Math.min(1, y / Math.max(1, content.getHeight())));
          break;
        case MotionEvent.ACTION_POINTER_DOWN:
        case MotionEvent.ACTION_POINTER_UP:
          // The first finger leads; when it is lifted the next one takes over from here.
          int next =
              e.getActionMasked() == MotionEvent.ACTION_POINTER_UP && e.getActionIndex() == 0
                  ? 1
                  : 0;
          base = content.getTranslationY();
          downY = e.getY(next);
          break;
        case MotionEvent.ACTION_UP:
          speed.computeCurrentVelocity(1000);
          float v = speed.getYVelocity(), at = content.getTranslationY();
          release();
          boolean far = at > content.getHeight() * .35f && v > -dp(200);
          if (!locked && (far || v > dp(600) && at > 0)) close(v);
          else settle(GROUP);
          break;
        case MotionEvent.ACTION_CANCEL:
          release();
          settle(GROUP);
          break;
        default:
          break;
      }
      return true;
    }

    private void release() {
      pulling = false;
      grip.animate().scaleX(1).setDuration(MED).start();
    }

    @Override
    protected void onDetachedFromWindow() {
      super.onDetachedFromWindow();
      if (speed != null) speed.recycle();
      speed = null;
    }

    void close() {
      close(0);
    }

    /** Closes the layer; a thrown sheet keeps the speed of the finger, in pixels per second. */
    private void close(float thrown) {
      if (closing) return;
      closing = true;
      keyboard(false, null);
      View under = below(this);
      if (under != null) under.setVisibility(VISIBLE);
      layers.remove(this);
      reachable();
      backHandler();
      if (onClose != null) onClose.run();
      Runnable end = () -> Stage.this.removeView(this);
      if (sheet) {
        float rest = content.getHeight() - content.getTranslationY();
        // The curve starts three times faster than its average.
        int ms = thrown <= 0 ? GROUP : (int) Math.max(PRESS, Math.min(GROUP, 3000 * rest / thrown));
        getChildAt(0).animate().alpha(0).setDuration(ms).start();
        content
            .animate()
            .translationY(content.getHeight())
            .setDuration(ms)
            .setInterpolator(EASE)
            .withEndAction(end)
            .start();
      } else {
        if (under != null)
          under
              .animate()
              .translationX(0)
              .setDuration(GROUP)
              .setInterpolator(EASE)
              .withLayer()
              .start();
        animate()
            .alpha(0)
            .translationX(dp(72))
            .setDuration(GROUP)
            .setInterpolator(EASE)
            .withLayer()
            .withEndAction(end)
            .start();
      }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent e) {
      return closing || super.dispatchTouchEvent(e);
    }
  }

  /** The nearest opaque view under a layer. */
  private View below(Layer l) {
    for (int i = layers.indexOf(l) - 1; i >= 0; i--) if (!layers.get(i).sheet) return layers.get(i);
    return home;
  }

  Sheet sheet(String title) {
    return new Sheet(title);
  }

  /** Bottom sheet that replaces system dialogs. */
  final class Sheet {
    private final LinearLayout panel = column(activity), body = column(activity);
    private final ScrollView scroll;
    private final View grip = new View(activity);
    private final TextView title;
    private LinearLayout buttons;
    private Layer layer;
    private Runnable closed;
    private EditText field;

    Sheet(String name) {
      android.graphics.drawable.GradientDrawable bg = shape(SURF, BORDER_HI, 0);
      float r = dp(18);
      bg.setCornerRadii(new float[] {r, r, r, r, 0, 0, 0, 0});
      panel.setBackground(bg);
      panel.setClickable(true);
      grip.setBackground(shape(FOCUS, 0, 2));
      LinearLayout.LayoutParams g = new LinearLayout.LayoutParams(dp(36), dp(4));
      g.gravity = Gravity.CENTER_HORIZONTAL;
      panel.addView(grip, g);
      title = label(activity, name, 18, TEXT, bold);
      title.setPadding(0, dp(16), 0, dp(10));
      if (Build.VERSION.SDK_INT >= 28) title.setAccessibilityHeading(true);
      panel.addView(title, -1, -2);
      scroll = new ScrollView(activity);
      scroll.addView(body);
      panel.addView(scroll, new LinearLayout.LayoutParams(-1, -2, 1));
    }

    void title(String value) {
      title.setText(value);
    }

    Sheet text(CharSequence value) {
      TextView v = label(activity, value, 14, MUTED, regular);
      v.setLineSpacing(dp(4), 1);
      v.setPadding(0, 0, 0, dp(6));
      body.addView(v, -1, -2);
      return this;
    }

    Sheet log(CharSequence value) {
      text(value);
      TextView v = (TextView) body.getChildAt(body.getChildCount() - 1);
      v.setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, 12 * font);
      v.setTextIsSelectable(true);
      return this;
    }

    Sheet view(View v, float height) {
      add(body, v, height, 6);
      return this;
    }

    Sheet choice(String value, int color, boolean selected, Runnable action) {
      TextView v = label(activity, value, 15, color, selected ? semi : regular);
      v.setGravity(Gravity.CENTER_VERTICAL);
      v.setPadding(dp(14), 0, dp(14), 0);
      v.setBackground(box(selected ? SURF_HI : 0x001b1b20, SURF_HI, 0, 10));
      springy(v);
      v.setSelected(selected);
      v.setOnClickListener(
          x -> {
            close();
            action.run();
          });
      add(body, v, 50, 2);
      return this;
    }

    EditText field(String hint, String value, boolean secret) {
      field = input(hint, 0);
      if (secret)
        field.setInputType(InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD);
      field.setTypeface(regular);
      field.setText(value);
      field.selectAll();
      field.setBackground(box(BG, BG, BORDER_HI, 10));
      view(field, 52);
      return field;
    }

    /** Adds a button to the bottom row; the action returns false to keep the sheet open. */
    Sheet button(String value, int style, java.util.function.BooleanSupplier action) {
      if (buttons == null) {
        buttons = row(activity);
        LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(-1, dp(48));
        p.topMargin = dp(16);
        panel.addView(buttons, p);
      }
      Widgets.Pill b =
          new Widgets.Pill(
              activity,
              0,
              value,
              () -> {
                if (action.getAsBoolean()) close();
              });
      if (style == 1) b.primary();
      if (style == 2) b.danger();
      LinearLayout.LayoutParams p = new LinearLayout.LayoutParams(0, -1, 1);
      if (buttons.getChildCount() > 0) p.leftMargin = dp(10);
      buttons.addView(b, p);
      return this;
    }

    Sheet button(String value) {
      return button(value, 0, () -> true);
    }

    Sheet onClose(Runnable r) {
      closed = r;
      return this;
    }

    Sheet lock() {
      layer.locked = true;
      return this;
    }

    Sheet show() {
      layer = new Layer(panel, true, closed);
      layer.scroll = scroll;
      layer.grip = grip;
      if (field == null) cascade(body, 8, 22);
      open(layer);
      if (field != null) keyboard(true, field);
      return this;
    }

    boolean showing() {
      return layer != null && !layer.closing;
    }

    void close() {
      if (layer != null) layer.close();
    }
  }

  /** Single-line text field in the desktop style. */
  EditText input(String hint, int icon) {
    EditText v =
        new EditText(activity) {
          @Override
          protected void onDraw(Canvas c) {
            super.onDraw(c);
            if (icon != 0)
              Ui.icon(
                  c, icon, getScrollX() + dp(20), getHeight() / 2f, 16, isFocused() ? TEXT : MUTED);
          }
        };
    v.setHint(hint);
    v.setHintTextColor(FAINT);
    v.setTextColor(TEXT);
    v.setTypeface(regular);
    v.setTextSize(android.util.TypedValue.COMPLEX_UNIT_PX, 14 * font);
    v.setSingleLine();
    v.setPadding(dp(icon == 0 ? 14 : 38), 0, dp(12), 0);
    android.graphics.drawable.StateListDrawable d =
        new android.graphics.drawable.StateListDrawable();
    d.setEnterFadeDuration(FAST);
    d.setExitFadeDuration(FAST);
    d.addState(new int[] {android.R.attr.state_focused}, shape(SURF, FOCUS, 9));
    d.addState(new int[] {}, shape(SURF, SURF, 9));
    v.setBackground(d);
    return v;
  }

  /** Header with a back arrow; more views can be added to its right side. */
  LinearLayout header(String name) {
    LinearLayout bar = row(activity);
    bar.setPadding(dp(6), 0, dp(12), 0);
    Widgets.IconButton b =
        new Widgets.IconButton(activity, R.drawable.ic_back, "Назад", this::back);
    bar.addView(b, dp(48), dp(48));
    TextView t = label(activity, name, 18, TEXT, bold);
    t.setSingleLine();
    t.setEllipsize(TextUtils.TruncateAt.END);
    if (Build.VERSION.SDK_INT >= 28) t.setAccessibilityHeading(true);
    bar.addView(t, new LinearLayout.LayoutParams(0, -2, 1));
    return bar;
  }
}
