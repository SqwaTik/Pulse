package io.sqwatik.pulse;

import android.content.*;
import android.database.*;
import android.net.Uri;
import android.os.*;
import android.provider.OpenableColumns;
import java.io.*;
import java.net.*;
import java.security.*;
import java.util.*;
import java.util.function.IntConsumer;
import org.json.*;

// Expose exactly one verified APK to the Android system installer via a temporary read grant.
public final class UpdateFile extends ContentProvider {
  static final Uri URI = Uri.parse("content://io.sqwatik.pulse.apk/Pulse.apk");
  static final String MIME = "application/vnd.android.package-archive";

  static File file(Context c) {
    return new File(c.getCacheDir(), "Pulse.apk");
  }

  public boolean onCreate() {
    return true;
  }

  public String getType(Uri uri) {
    return URI.equals(uri) ? MIME : null;
  }

  public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
    if (!URI.equals(uri) || !"r".equals(mode)) throw new FileNotFoundException();
    return ParcelFileDescriptor.open(file(getContext()), ParcelFileDescriptor.MODE_READ_ONLY);
  }

  public Cursor query(Uri u, String[] cols, String sel, String[] args, String order) {
    if (!URI.equals(u)) return null;
    if (cols == null) cols = new String[] {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
    MatrixCursor cursor = new MatrixCursor(cols);
    MatrixCursor.RowBuilder row = cursor.newRow();
    for (String col : cols)
      row.add(
          OpenableColumns.SIZE.equals(col)
              ? file(getContext()).length()
              : OpenableColumns.DISPLAY_NAME.equals(col) ? "Pulse.apk" : null);
    return cursor;
  }

  public Uri insert(Uri u, ContentValues v) {
    throw new UnsupportedOperationException();
  }

  public int update(Uri u, ContentValues v, String s, String[] a) {
    throw new UnsupportedOperationException();
  }

  public int delete(Uri u, String s, String[] a) {
    throw new UnsupportedOperationException();
  }

  static void download(Context c, JSONObject r, IntConsumer progress) throws Exception {
    long size = r.getLong("size");
    if (size <= 0 || size > 300000000) throw new IOException();
    URL url = new URL(Updates.WEB + "download/" + r.getString("tag") + "/Pulse.apk");
    HttpURLConnection conn = (HttpURLConnection) url.openConnection();
    conn.setConnectTimeout(15000);
    conn.setReadTimeout(30000);
    File tmp = File.createTempFile("update-", ".apk", c.getCacheDir());
    try {
      MessageDigest sha = MessageDigest.getInstance("SHA-256");
      long count = 0;
      int last = -1;
      try (InputStream in = conn.getInputStream();
          FileOutputStream out = new FileOutputStream(tmp)) {
        byte[] buf = new byte[65536];
        for (int n; (n = in.read(buf)) != -1; ) {
          if (Thread.currentThread().isInterrupted()) throw new InterruptedIOException();
          count += n;
          if (count > size) throw new IOException();
          sha.update(buf, 0, n);
          out.write(buf, 0, n);
          int percent = (int) (100 * count / size);
          if (percent != last) {
            progress.accept(percent);
            last = percent;
          }
        }
        out.getFD().sync();
      }
      String hash =
          String.format(Locale.ROOT, "sha256:%064x", new java.math.BigInteger(1, sha.digest()));
      if (count != size || !hash.equals(r.getString("hash"))) throw new SecurityException();
      android.content.pm.PackageManager pm = c.getPackageManager();
      android.content.pm.PackageInfo info =
          pm.getPackageArchiveInfo(
              tmp.getAbsolutePath(), android.content.pm.PackageManager.GET_SIGNATURES);
      android.content.pm.PackageInfo here =
          pm.getPackageInfo(c.getPackageName(), android.content.pm.PackageManager.GET_SIGNATURES);
      if (info == null
          || !info.packageName.equals(here.packageName)
          || info.versionCode <= here.versionCode
          || !("v" + info.versionName).equals(r.getString("tag"))
          || (r.optInt("code") > 0 && info.versionCode != r.optInt("code"))
          || info.signatures == null
          || !Arrays.equals(info.signatures, here.signatures)) throw new SecurityException();
      if (!tmp.renameTo(file(c))) throw new IOException();
    } finally {
      conn.disconnect();
      tmp.delete();
    }
  }
}
