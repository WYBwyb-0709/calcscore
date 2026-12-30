package com.calcscore.app;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;

import java.io.File;
import java.io.FileNotFoundException;

/**
 * 零依赖的 APK 提供者：仅以只读方式暴露私有缓存中的待安装更新包。
 * 替代 androidx.core.FileProvider，避免引入任何第三方库。
 */
public class ApkProvider extends ContentProvider {
    public static final String AUTHORITY = "com.calcscore.app.apk";

    public static Uri uriFor(File file) {
        return new Uri.Builder().scheme("content")
                .authority(AUTHORITY)
                .appendPath(file.getName())
                .build();
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri uri, String mode) throws FileNotFoundException {
        if (!"r".equals(mode)) {
            throw new FileNotFoundException("只读提供");
        }
        String name = uri.getLastPathSegment();
        if (name == null || !name.startsWith("update-") || !name.endsWith(".apk")
                || name.contains("/") || name.contains("\\") || name.contains("..")) {
            throw new FileNotFoundException("非法路径");
        }
        File file = new File(getContext().getCacheDir(), "update/" + name);
        if (!file.isFile()) {
            throw new FileNotFoundException("更新包不存在");
        }
        return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public String getType(Uri uri) {
        return "application/vnd.android.package-archive";
    }

    @Override
    public Cursor query(Uri uri, String[] projection, String selection, String[] args, String sort) {
        return null;
    }

    @Override
    public Uri insert(Uri uri, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri uri, String selection, String[] args) {
        return 0;
    }

    @Override
    public int update(Uri uri, ContentValues values, String selection, String[] args) {
        return 0;
    }
}
