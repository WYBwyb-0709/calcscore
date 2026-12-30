package com.calcscore.app;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.ContentValues;
import android.content.DialogInterface;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.database.Cursor;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.graphics.pdf.PdfDocument;
import android.provider.DocumentsContract;
import android.provider.MediaStore;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.util.Log;
import android.webkit.DownloadListener;
import android.webkit.ValueCallback;
import android.webkit.WebChromeClient;
import android.webkit.WebResourceRequest;
import android.webkit.WebSettings;
import android.webkit.WebView;
import android.webkit.WebViewClient;
import android.widget.Button;
import android.widget.Toast;

import org.json.JSONObject;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * 极简外壳：启动 Rust 本地计算服务，WebView 承载纯 HTML/CSS 界面。
 * 页面本身不含任何 <script>；WebView 仅开启脚本引擎以保证系统文件选择器可正常唤起。
 * 无 Electron / 无第三方依赖。
 */
public class MainActivity extends Activity {
    static {
        System.loadLibrary("calcscore");
    }

    private static native int nativeStartServer();

    private static final int REQ_PICK_AUDIO = 1001;
    private static final int REQ_INSTALL_PERMISSION = 1002;
    // 静态版本清单：无 GitHub API 速率限制，几百字节；多源回退兼顾国内网络
    private static final String[] UPDATE_MANIFESTS = {
            "https://cdn.jsdelivr.net/gh/WYBwyb-0709/calcscore@main/update.json",
            "https://raw.githubusercontent.com/WYBwyb-0709/calcscore/main/update.json",
            "https://github.com/WYBwyb-0709/calcscore/raw/main/update.json"
    };
    private static final String APK_PREFIX =
            "https://github.com/WYBwyb-0709/calcscore/releases/download/";
    private static final long CHECK_INTERVAL_MS = 24L * 60 * 60 * 1000;

    private WebView web;
    private ValueCallback<Uri[]> filePathCallback;
    private File pendingApk;
    private static volatile String lastManifestError = "";

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        int port = nativeStartServer();
        if (port <= 0) {
            String reason;
            switch (port) {
                case -2:
                    reason = "本地计算引擎启动失败\n缺少网络权限（INTERNET），无法创建本地服务";
                    break;
                case -3:
                    reason = "本地计算引擎启动失败\n端口被占用，请关闭其他应用后重试";
                    break;
                default:
                    reason = "本地计算引擎启动失败\n错误码 " + port;
                    break;
            }
            Toast.makeText(this, reason, Toast.LENGTH_LONG).show();
            finish();
            return;
        }

        web = new WebView(this);
        setContentView(web);

        WebSettings s = web.getSettings();
        // 页面为零 JS 的纯 HTML/CSS；此处开启脚本引擎仅用于让系统文件选择器稳定唤起
        s.setJavaScriptEnabled(true);
        s.setAllowFileAccess(false);
        s.setAllowContentAccess(true);
        s.setDomStorageEnabled(false);
        s.setDatabaseEnabled(false);
        s.setCacheMode(WebSettings.LOAD_NO_CACHE);
        s.setMediaPlaybackRequiresUserGesture(false);

        web.setWebViewClient(new WebViewClient() {
            @Override
            public boolean shouldOverrideUrlLoading(WebView view, WebResourceRequest request) {
                return handleUrl(request.getUrl() != null ? request.getUrl().toString() : null);
            }

            @Override
            public boolean shouldOverrideUrlLoading(WebView view, String url) {
                return handleUrl(url);
            }

            private boolean handleUrl(String url) {
                if (url != null && url.contains("/update/check")) {
                    Log.d("CalcUpdate", "check button clicked");
                    checkUpdate(true);
                    return true;
                }
                if (url != null && url.contains("/download/")) {
                    new Thread(new Runnable() {
                        @Override
                        public void run() {
                            saveDownload(url);
                        }
                    }).start();
                    return true;
                }
                return false;
            }
        });
        web.setWebChromeClient(new WebChromeClient() {
            @Override
            public boolean onShowFileChooser(WebView view, ValueCallback<Uri[]> callback,
                                             FileChooserParams params) {
                if (filePathCallback != null) {
                    filePathCallback.onReceiveValue(null);
                }
                filePathCallback = callback;
                Intent pick = new Intent(Intent.ACTION_GET_CONTENT);
                pick.setType("*/*");
                pick.addCategory(Intent.CATEGORY_OPENABLE);
                pick.putExtra(Intent.EXTRA_MIME_TYPES,
                        new String[]{"audio/*", "application/octet-stream", "*/*"});
                try {
                    startActivityForResult(Intent.createChooser(pick, "选择音频文件"), REQ_PICK_AUDIO);
                } catch (Exception e) {
                    filePathCallback = null;
                    Toast.makeText(MainActivity.this, "无法打开文件选择器", Toast.LENGTH_SHORT).show();
                    return false;
                }
                return true;
            }
        });
        web.setDownloadListener(new DownloadListener() {
            @Override
            public void onDownloadStart(String url, String userAgent, String contentDisposition,
                                        String mimeType, long contentLength) {
                new Thread(new Runnable() {
                    @Override
                    public void run() {
                        saveDownload(url);
                    }
                }).start();
            }
        });
        web.loadUrl("http://127.0.0.1:" + port + "/");
        // 冷启动静默检查一次，之后每 24 小时最多一次；有更新才提示
        checkUpdate(false);
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (pendingApk != null && pendingApk.isFile()
                && (Build.VERSION.SDK_INT < 26 || getPackageManager().canRequestPackageInstalls())) {
            File apk = pendingApk;
            pendingApk = null;
            installApk(apk);
        }
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_INSTALL_PERMISSION) {
            pendingApk = (pendingApk != null && pendingApk.isFile()) ? pendingApk : null;
            if (pendingApk != null) {
                File apk = pendingApk;
                pendingApk = null;
                installApk(apk);
            } else if (Build.VERSION.SDK_INT >= 26 && !getPackageManager().canRequestPackageInstalls()) {
                uiToast("未授予安装权限，无法自动更新");
            }
            return;
        }
        if (requestCode != REQ_PICK_AUDIO || filePathCallback == null) {
            return;
        }
        Uri[] result = null;
        if (resultCode == RESULT_OK && data != null) {
            Uri uri = data.getData();
            if (uri == null && data.getClipData() != null && data.getClipData().getItemCount() > 0) {
                uri = data.getClipData().getItemAt(0).getUri();
            }
            if (uri != null) {
                try {
                    result = new Uri[]{copyToCache(uri)};
                } catch (Exception e) {
                    Toast.makeText(MainActivity.this, "读取音频失败：" + e.getMessage(),
                            Toast.LENGTH_LONG).show();
                    result = null;
                }
            }
        }
        filePathCallback.onReceiveValue(result);
        filePathCallback = null;
    }

    /**
     * 将任意来源（本地文件/云盘）的音频复制到应用私有缓存，再以 content:// 暴露，
     * 避免 Android 7+ 对 file:// 跨进程访问的限制，同时保留原始扩展名供解码器识别。
     */
    private Uri copyToCache(Uri uri) throws Exception {
        String name = "upload.bin";
        Cursor cursor = getContentResolver().query(uri, null, null, null, null);
        if (cursor != null) {
            try {
                int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0 && cursor.moveToFirst()) {
                    String raw = cursor.getString(idx);
                    if (raw != null && raw.length() > 0) {
                        name = raw.replaceAll("[^A-Za-z0-9._\\u4e00-\\u9fa5-]", "_");
                    }
                }
            } finally {
                cursor.close();
            }
        }
        File dir = new File(getCacheDir(), "audio");
        if (!dir.exists() && !dir.mkdirs()) {
            throw new Exception("无法创建缓存目录");
        }
        File out = new File(dir, name);
        InputStream in = getContentResolver().openInputStream(uri);
        if (in == null) {
            throw new Exception("无法打开音频");
        }
        OutputStream fo = new FileOutputStream(out);
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) > 0) {
            fo.write(buf, 0, n);
        }
        fo.close();
        in.close();
        return AudioProvider.uriFor(out);
    }

    /**
     * 从本地 Rust 服务取回谱面 TXT，按 ?fmt=png|pdf|txt 生成图片/PDF/纯文本，
     * 统一落到「下载 / CalcScore」文件夹，并直接打开该文件夹。
     */
    private void saveDownload(String url) {
        try {
            String fmt = "txt";
            int q = url.indexOf('?');
            String realUrl = url;
            if (q > 0) {
                realUrl = url.substring(0, q);
                Matcher fm = Pattern.compile("(?:^|&)fmt=(png|pdf|txt)").matcher(url.substring(q + 1));
                if (fm.find()) {
                    fmt = fm.group(1);
                }
            }
            HttpURLConnection conn = (HttpURLConnection) new URL(realUrl).openConnection();
            conn.setConnectTimeout(10000);
            conn.setReadTimeout(20000);
            InputStream in = conn.getInputStream();
            ByteArrayOutputStream buf = new ByteArrayOutputStream();
            copy(in, buf);
            in.close();
            conn.disconnect();

            String txt = new String(buf.toByteArray(), StandardCharsets.UTF_8);
            String title = scoreTitle(txt);
            String info = scoreInfo(txt);
            String[] lines = scoreLines(txt);
            byte[] data = buf.toByteArray();
            String mime = "text/plain";
            String ext = "txt";
            if ("png".equals(fmt)) {
                data = renderPng(title, info, lines);
                mime = "image/png";
                ext = "png";
            } else if ("pdf".equals(fmt)) {
                data = renderPdf(title, info, lines);
                mime = "application/pdf";
                ext = "pdf";
            }
            String name = title + "." + ext;
            String rel;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                rel = Environment.DIRECTORY_DOWNLOADS + "/CalcScore";
                ContentValues values = new ContentValues();
                values.put(MediaStore.Downloads.DISPLAY_NAME, name);
                values.put(MediaStore.Downloads.MIME_TYPE, mime);
                values.put(MediaStore.Downloads.RELATIVE_PATH, rel);
                values.put(MediaStore.Downloads.IS_PENDING, 1);
                Uri saved = getContentResolver().insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values);
                if (saved == null) {
                    throw new Exception("无法写入下载目录");
                }
                OutputStream fo = getContentResolver().openOutputStream(saved);
                if (fo == null) {
                    throw new Exception("无法写入下载目录");
                }
                fo.write(data);
                fo.close();
                values.clear();
                values.put(MediaStore.Downloads.IS_PENDING, 0);
                getContentResolver().update(saved, values, null, null);
            } else {
                File dir = new File(getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), "CalcScore");
                if (dir == null || (!dir.exists() && !dir.mkdirs())) {
                    throw new Exception("无法创建下载目录");
                }
                File out = new File(dir, name);
                FileOutputStream fo = new FileOutputStream(out);
                fo.write(data);
                fo.close();
                rel = out.getAbsolutePath().replace(
                        Environment.getExternalStorageDirectory().getAbsolutePath() + "/", "");
            }
            final String finalName = name;
            final String finalRel = rel;
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    Toast.makeText(MainActivity.this, "谱面已保存：" + finalName, Toast.LENGTH_SHORT).show();
                    openFolder(finalRel);
                }
            });
        } catch (final Exception e) {
            runOnUiThread(new Runnable() {
                @Override
                public void run() {
                    Toast.makeText(MainActivity.this, "保存失败：" + e.getMessage(), Toast.LENGTH_LONG).show();
                }
            });
        }
    }

    /** 用系统文件管理器直接定位到谱子目录 */
    private void openFolder(String rel) {
        try {
            Uri uri = DocumentsContract.buildDocumentUri(
                    "com.android.externalstorage.documents", "primary:" + rel);
            Intent intent = new Intent(Intent.ACTION_VIEW);
            intent.setDataAndType(uri, "vnd.android.document/directory");
            intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
        } catch (Exception e) {
            Toast.makeText(this, "谱子位于：下载 / CalcScore", Toast.LENGTH_LONG).show();
        }
    }

    private static String scoreTitle(String txt) {
        String line = txt.split("\n")[0].trim();
        String name = line.replaceFirst("^计算器谱合集\\s*·\\s*", "").trim();
        name = name.replaceFirst("\\.[A-Za-z0-9]{2,5}$", "");
        name = name.replaceAll("[/\\\\:*?\"<>|\\r\\n]", "_");
        if (name.length() > 48) {
            name = name.substring(0, 48);
        }
        return name.isEmpty() ? "calcscore" : name;
    }

    private static String scoreInfo(String txt) {
        for (String ln : txt.split("\n")) {
            if (ln.startsWith("BPM ")) {
                return ln.trim();
            }
        }
        return "";
    }

    private static String[] scoreLines(String txt) {
        int start = txt.indexOf("【计算器按键谱");
        if (start < 0) {
            return new String[0];
        }
        start = txt.indexOf('\n', start);
        if (start < 0) {
            return new String[0];
        }
        ArrayList<String> out = new ArrayList<String>();
        for (String ln : txt.substring(start + 1).split("\n")) {
            String s = ln.trim();
            if (s.isEmpty() || s.startsWith("【") || s.startsWith("记号：")
                    || s.startsWith("键位：") || s.startsWith("---")) {
                break;
            }
            out.add(s);
        }
        return out.toArray(new String[0]);
    }

    private static final int PAGE_W = 595;
    private static final int PAGE_H = 842;
    private static final int HEAD_H = 116;
    private static final int ROW_H = 48;
    private static final int FOOT_H = 46;
    private static final int LEFT = 18;
    private static final int NUM_W = 52;
    private static final int CELL_W = 31;

    /** 深紫底点阵谱，PNG 与 PDF 共用同一套绘制，零外部依赖 */
    private static int drawScore(Canvas c, String title, String info, String[] lines, int y0, int maxRows) {
        Paint headBg = new Paint();
        headBg.setColor(Color.parseColor("#f2eef8"));
        c.drawRect(0, 0, PAGE_W, HEAD_H, headBg);

        Paint titleP = new Paint(Paint.ANTI_ALIAS_FLAG);
        titleP.setColor(Color.parseColor("#251c36"));
        titleP.setTextSize(24);
        titleP.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        c.drawText(title, LEFT, 40, titleP);

        Paint infoP = new Paint(Paint.ANTI_ALIAS_FLAG);
        infoP.setColor(Color.parseColor("#5c4a7a"));
        infoP.setTextSize(16);
        c.drawText(info, LEFT, 70, infoP);
        c.drawText("每行 16 格 = 1 小节 · . 空位/延音 · _ 休止", LEFT, 96, infoP);

        Paint sep = new Paint();
        sep.setColor(Color.parseColor("#3a2d52"));
        int count = Math.min(maxRows, lines.length - y0);
        Paint numP = new Paint(Paint.ANTI_ALIAS_FLAG);
        numP.setColor(Color.parseColor("#9280b0"));
        numP.setTextSize(17);
        numP.setTypeface(Typeface.MONOSPACE);
        Paint keyP = new Paint(Paint.ANTI_ALIAS_FLAG);
        keyP.setColor(Color.parseColor("#e8dcfb"));
        keyP.setTextSize(28);
        keyP.setTypeface(Typeface.create(Typeface.DEFAULT, Typeface.BOLD));
        Paint dotP = new Paint(keyP);
        dotP.setColor(Color.parseColor("#9d8bbd"));
        Paint opP = new Paint(keyP);
        opP.setColor(Color.WHITE);
        Paint opBg = new Paint();
        opBg.setColor(Color.parseColor("#7b3fc4"));

        for (int i = 0; i < count; i++) {
            String row = lines[y0 + i];
            int top = HEAD_H + i * ROW_H;
            c.drawLine(0, top + ROW_H - 1, PAGE_W, top + ROW_H - 1, sep);
            int no = y0 + i + 1;
            c.drawText((no < 10 ? "0" : "") + no, LEFT, top + 32, numP);
            int cols = Math.min(16, row.length());
            for (int col = 0; col < cols; col++) {
                char ch = row.charAt(col);
                float x = LEFT + NUM_W + col * CELL_W + 4;
                float baseline = top + 34;
                if (ch == '÷' || ch == '×' || ch == '-' || ch == '+') {
                    c.drawRect(x - 4, top + 7, x + 19, top + 41, opBg);
                    c.drawText(String.valueOf(ch), x, baseline, opP);
                } else if (ch == '.' || ch == '_') {
                    c.drawText(String.valueOf(ch), x, baseline, dotP);
                } else {
                    c.drawText(String.valueOf(ch), x, baseline, keyP);
                }
            }
        }
        return count;
    }

    private static byte[] renderPng(String title, String info, String[] lines) {
        int h = HEAD_H + lines.length * ROW_H + FOOT_H;
        Bitmap bmp = Bitmap.createBitmap(PAGE_W, h, Bitmap.Config.ARGB_8888);
        Canvas c = new Canvas(bmp);
        c.drawColor(Color.parseColor("#241a35"));
        drawScore(c, title, info, lines, 0, lines.length);
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        bmp.compress(Bitmap.CompressFormat.PNG, 100, bos);
        bmp.recycle();
        return bos.toByteArray();
    }

    private static byte[] renderPdf(String title, String info, String[] lines) throws Exception {
        PdfDocument doc = new PdfDocument();
        int perPage = (PAGE_H - HEAD_H - FOOT_H) / ROW_H;
        int total = Math.max(1, lines.length);
        for (int start = 0; start < total; start += perPage) {
            PdfDocument.PageInfo pi = new PdfDocument.PageInfo.Builder(
                    PAGE_W, PAGE_H, start / perPage + 1).create();
            PdfDocument.Page page = doc.startPage(pi);
            Canvas c = page.getCanvas();
            c.drawColor(Color.parseColor("#241a35"));
            drawScore(c, title, info, lines, start, perPage);
            doc.finishPage(page);
        }
        ByteArrayOutputStream bos = new ByteArrayOutputStream();
        try {
            doc.writeTo(bos);
        } finally {
            doc.close();
        }
        return bos.toByteArray();
    }

    private static void copy(InputStream in, OutputStream out) throws Exception {
        byte[] buf = new byte[8192];
        int n;
        while ((n = in.read(buf)) > 0) {
            out.write(buf, 0, n);
        }
    }

    /* ---------------- 自动更新：GitHub Releases 静态清单 → 下载 APK → 系统安装 ---------------- */

    private void uiToast(final String msg) {
        runOnUiThread(new Runnable() {
            @Override
            public void run() {
                Toast.makeText(MainActivity.this, msg, Toast.LENGTH_SHORT).show();
            }
        });
    }

    private void tintDialog(AlertDialog d) {
        int[] ids = {AlertDialog.BUTTON_POSITIVE, AlertDialog.BUTTON_NEUTRAL, AlertDialog.BUTTON_NEGATIVE};
        for (int id : ids) {
            Button b = d.getButton(id);
            if (b != null) {
                b.setTextColor(Color.parseColor("#7b3fc4"));
            }
        }
    }

    /** manual=true 时忽略 24 小时节流，立即检查并反馈结果 */
    private void checkUpdate(final boolean manual) {
        final SharedPreferences sp = getSharedPreferences("update", MODE_PRIVATE);
        long last = sp.getLong("last_check", 0);
        if (!manual && System.currentTimeMillis() - last < CHECK_INTERVAL_MS) {
            return;
        }
        sp.edit().putLong("last_check", System.currentTimeMillis()).apply();
        Log.d("CalcUpdate", "check manual=" + manual + " local=" + currentVersion());
        if (manual) {
            uiToast("正在检查更新…");
        }
        new Thread(new Runnable() {
            @Override
            public void run() {
                final String[] manifest = fetchManifest();
                if (manifest == null) {
                    if (manual) {
                        uiToast("cert".equals(lastManifestError)
                                ? "检查失败：证书校验异常，请检查系统时间或网络"
                                : "检查失败：无法读取更新信息");
                    }
                    return;
                }
                final String ver = manifest[0];
                final String notes = manifest[2];
                String cur = currentVersion();
                Log.d("CalcUpdate", "remote=" + ver + " local=" + cur);
                if (compareVersion(ver, cur) <= 0) {
                    if (manual) {
                        uiToast("当前已是最新版本 v" + cur);
                    }
                    return;
                }
                if (ver.equals(sp.getString("skip_version", ""))) {
                    return;
                }
                runOnUiThread(new Runnable() {
                    @Override
                    public void run() {
                        showUpdateDialog(ver, notes, manifest[1]);
                    }
                });
            }
        }).start();
    }

    /** 依次尝试多个静态源读取 update.json；只接受本仓库 GitHub Release 的 APK 链接 */
    private static String[] fetchManifest() {
        for (String manifestUrl : UPDATE_MANIFESTS) {
            HttpURLConnection c = null;
            try {
                c = (HttpURLConnection) new URL(manifestUrl).openConnection();
                c.setConnectTimeout(5000);
                c.setReadTimeout(6000);
                c.setRequestProperty("User-Agent", "CalcScore-Android");
                c.setRequestProperty("Cache-Control", "no-cache");
                int code = c.getResponseCode();
                Log.d("CalcUpdate", "manifest " + manifestUrl + " HTTP " + code);
                if (code != 200) {
                    continue;
                }
                ByteArrayOutputStream bos = new ByteArrayOutputStream();
                copy(c.getInputStream(), bos);
                JSONObject o = new JSONObject(new String(bos.toByteArray(), StandardCharsets.UTF_8));
                String ver = cleanVersion(o.optString("version", ""));
                String url = o.optString("url", "");
                String notes = o.optString("notes", "");
                if (ver.isEmpty() || !url.startsWith(APK_PREFIX) || !url.endsWith(".apk")) {
                    Log.d("CalcUpdate", "invalid manifest content");
                    continue;
                }
                return new String[]{ver, url, notes};
            } catch (Exception e) {
                Log.d("CalcUpdate", "manifest fail " + manifestUrl + ": " + e.getMessage());
                lastManifestError = e instanceof java.security.cert.CertPathValidatorException
                        || e instanceof javax.net.ssl.SSLHandshakeException ? "cert" : "net";
                // 换下一个镜像源
            } finally {
                if (c != null) {
                    c.disconnect();
                }
            }
        }
        return null;
    }

    private String currentVersion() {
        try {
            return getPackageManager().getPackageInfo(getPackageName(), 0).versionName;
        } catch (PackageManager.NameNotFoundException e) {
            return "0.0.0";
        }
    }

    private static String cleanVersion(String s) {
        String v = s.trim().replaceFirst("^[vV]", "");
        return v.matches("[0-9]+(\\.[0-9]+)*") ? v : "";
    }

    /** 逐段比较 x.y.z 版本号，返回 >0 表示 a 比 b 新 */
    private static int compareVersion(String a, String b) {
        String[] pa = a.split("\\.");
        String[] pb = b.split("\\.");
        int n = Math.max(pa.length, pb.length);
        for (int i = 0; i < n; i++) {
            int x = i < pa.length ? parseInt(pa[i]) : 0;
            int y = i < pb.length ? parseInt(pb[i]) : 0;
            if (x != y) {
                return x > y ? 1 : -1;
            }
        }
        return 0;
    }

    private static int parseInt(String s) {
        try {
            return Integer.parseInt(s);
        } catch (Exception e) {
            return 0;
        }
    }

    private void showUpdateDialog(final String ver, final String notes, final String url) {
        String msg = (notes == null || notes.isEmpty() ? "性能优化与问题修复" : notes)
                + "\n\n是否现在下载并安装？";
        AlertDialog d = new AlertDialog.Builder(this)
                .setTitle("发现新版本 v" + ver)
                .setMessage(msg)
                .setPositiveButton("立即更新", new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface dialog, int which) {
                        downloadApk(ver, url);
                    }
                })
                .setNeutralButton("忽略此版本", new DialogInterface.OnClickListener() {
                    @Override
                    public void onClick(DialogInterface dialog, int which) {
                        getSharedPreferences("update", MODE_PRIVATE)
                                .edit().putString("skip_version", ver).apply();
                    }
                })
                .setNegativeButton("稍后", null)
                .show();
        tintDialog(d);
    }

    private void downloadApk(final String ver, final String url) {
        Log.d("CalcUpdate", "download " + ver + " " + url);
        uiToast("正在下载更新 v" + ver + "…");
        new Thread(new Runnable() {
            @Override
            public void run() {
                HttpURLConnection c = null;
                try {
                    File dir = new File(getCacheDir(), "update");
                    if (!dir.exists() && !dir.mkdirs()) {
                        throw new Exception("无法创建更新目录");
                    }
                    File tmp = new File(dir, "update-" + ver + ".part");
                    final File apk = new File(dir, "update-" + ver + ".apk");
                    c = (HttpURLConnection) new URL(url).openConnection();
                    c.setConnectTimeout(8000);
                    c.setReadTimeout(30000);
                    c.setRequestProperty("User-Agent", "CalcScore-Android");
                    if (c.getResponseCode() != 200) {
                        throw new Exception("下载失败 HTTP " + c.getResponseCode());
                    }
                    FileOutputStream fo = new FileOutputStream(tmp);
                    copy(c.getInputStream(), fo);
                    fo.close();
                    if (tmp.length() < 200000) {
                        throw new Exception("更新包不完整");
                    }
                    FileInputStream fi = new FileInputStream(tmp);
                    int b1 = fi.read();
                    int b2 = fi.read();
                    fi.close();
                    if (b1 != 'P' || b2 != 'K') {
                        throw new Exception("更新包格式错误");
                    }
                    if (apk.exists() && !apk.delete()) {
                        throw new Exception("无法覆盖旧更新包");
                    }
                    if (!tmp.renameTo(apk)) {
                        throw new Exception("无法保存更新包");
                    }
                    Log.d("CalcUpdate", "downloaded " + apk.length() + " bytes");
                    runOnUiThread(new Runnable() {
                        @Override
                        public void run() {
                            installApk(apk);
                        }
                    });
                } catch (final Exception e) {
                    Log.d("CalcUpdate", "download fail: " + e.getMessage());
                    uiToast("更新失败：" + e.getMessage());
                } finally {
                    if (c != null) {
                        c.disconnect();
                    }
                }
            }
        }).start();
    }

    private void installApk(final File apk) {
        if (apk == null || !apk.isFile()) {
            return;
        }
        Log.d("CalcUpdate", "install " + apk.getName());
        if (Build.VERSION.SDK_INT >= 26 && !getPackageManager().canRequestPackageInstalls()) {
            pendingApk = apk;
            AlertDialog d = new AlertDialog.Builder(this)
                    .setTitle("需要安装权限")
                    .setMessage("请允许「计算器谱工坊」安装未知应用，以完成自动更新。")
                    .setPositiveButton("去设置", new DialogInterface.OnClickListener() {
                        @Override
                        public void onClick(DialogInterface dialog, int which) {
                            try {
                                Intent it = new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES);
                                it.setData(Uri.parse("package:" + getPackageName()));
                                startActivityForResult(it, REQ_INSTALL_PERMISSION);
                            } catch (Exception e) {
                                uiToast("无法打开安装权限设置");
                            }
                        }
                    })
                    .setNegativeButton("取消", null)
                    .show();
            tintDialog(d);
            return;
        }
        Intent it = new Intent(Intent.ACTION_VIEW);
        it.setDataAndType(ApkProvider.uriFor(apk), "application/vnd.android.package-archive");
        it.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_ACTIVITY_NEW_TASK);
        try {
            startActivity(it);
        } catch (Exception e) {
            uiToast("无法打开安装器：" + e.getMessage());
        }
    }

    @Override
    public void onBackPressed() {
        if (web != null && web.canGoBack()) {
            web.goBack();
        } else {
            super.onBackPressed();
        }
    }

    @Override
    protected void onDestroy() {
        if (filePathCallback != null) {
            filePathCallback.onReceiveValue(null);
            filePathCallback = null;
        }
        super.onDestroy();
    }
}
