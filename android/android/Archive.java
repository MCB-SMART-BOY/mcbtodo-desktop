package dev.gpui.mobile;

import android.content.Context;
import android.net.Uri;
import android.system.ErrnoException;
import android.system.Os;

import org.json.JSONObject;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.Locale;
import java.util.Map;
import java.util.TimeZone;

/** Only the document picker sees external URIs. Never infer a path from a URI. */
final class Archive {
    private static final long LIMIT = 256L * 1024 * 1024;
    private static boolean configured;

    static synchronized void configure(Context context) throws ErrnoException {
        if (configured) return;
        Os.setenv("RUST_MIN_STACK", "8388608", true);
        Os.setenv("HOME", context.getFilesDir().getAbsolutePath(), true);
        Os.setenv("TMPDIR", context.getCacheDir().getAbsolutePath(), true);
        Os.setenv("TZ", TimeZone.getDefault().getID(), true);
        configured = true;
    }

    // Read through the platform so its backup recovery runs before checking the
    // file. A corrupt preference file can otherwise look like an empty map.
    static JSONObject request(Context context, String operation, String token) throws Exception {
        JSONObject command = new JSONObject().put("op", operation);
        if (token != null) command.put("token", token);
        if (operation.equals("backup") || operation.equals("export_lab") || operation.equals("cancel")) return command;
        Map<String, ?> prefs = context.getSharedPreferences("decisions", Context.MODE_PRIVATE).getAll();
        if (prefs.containsKey("pending") && !(prefs.get("pending") instanceof String))
            throw new IOException("invalid pending preference");
        File directory = new File(context.getDataDir(), "shared_prefs");
        File xml = new File(directory, "decisions.xml");
        if (new File(directory, "decisions.xml.bak").exists())
            throw new IOException("unrecovered preferences");
        if (prefs.isEmpty() && xml.exists()) {
            // Android writes an empty <map/> after clearing the final entry.
            try (InputStream in = new FileInputStream(xml)) {
                org.xmlpull.v1.XmlPullParser parser = android.util.Xml.newPullParser();
                parser.setInput(in, "UTF-8");
                if (parser.nextTag() != org.xmlpull.v1.XmlPullParser.START_TAG
                        || !"map".equals(parser.getName())
                        || parser.nextTag() != org.xmlpull.v1.XmlPullParser.END_TAG)
                    throw new IOException("unreadable preferences");
                while (parser.next() != org.xmlpull.v1.XmlPullParser.END_DOCUMENT) {
                    if (!parser.isWhitespace()) throw new IOException("invalid preference trailer");
                }
            }
        }
        return command.put("pending", prefs.containsKey("pending") ? prefs.get("pending") : JSONObject.NULL)
                .put("has_history", prefs.containsKey("acknowledged") || prefs.containsKey("retired"));
    }

    static File input(Context context) {
        return new File(context.getFilesDir(), "workspace.in.tar");
    }

    private static void document(Uri uri) throws IOException {
        if (uri == null || !"content".equals(uri.getScheme())) throw new IOException("missing document");
    }

    static String copy(InputStream in, OutputStream out) throws Exception {
        if (in == null) throw new IOException("document unavailable");
        MessageDigest digest = MessageDigest.getInstance("SHA-256");
        byte[] buffer = new byte[32768];
        long size = 0;
        for (int n; (n = in.read(buffer)) != -1;) {
            size += n;
            if (n == 0 || size > LIMIT) throw new IOException("bad archive size");
            if (out != null) out.write(buffer, 0, n);
            digest.update(buffer, 0, n);
        }
        if (size == 0) throw new IOException("empty document");
        StringBuilder result = new StringBuilder();
        for (byte b : digest.digest()) result.append(String.format(Locale.ROOT, "%02x", b & 255));
        return result.toString();
    }

    static String receive(Context context, Uri uri) throws Exception {
        document(uri);
        File dest = input(context);
        if (!Files.notExists(dest.toPath(), LinkOption.NOFOLLOW_LINKS))
            throw new IOException("unfinished import");
        File temp = new File(context.getFilesDir(), ".transfer-in.tmp");
        Files.deleteIfExists(temp.toPath());
        if (!temp.createNewFile()) throw new IOException("staging unavailable");
        try {
            String hash;
            try (InputStream in = context.getContentResolver().openInputStream(uri);
                 FileOutputStream out = new FileOutputStream(temp)) {
                hash = copy(in, out);
                out.getFD().sync();
            }
            Files.move(temp.toPath(), dest.toPath(), StandardCopyOption.ATOMIC_MOVE);
            return hash;
        } finally {
            Files.deleteIfExists(temp.toPath());
        }
    }

    static File output(Context context) {
        return new File(context.getFilesDir(), "workspace.out.tar");
    }

    static void sendNew(Context context, Uri uri, String expected) throws Exception {
        document(uri);
        // Even a provider that returns an existing document must not cause
        // an earlier backup to be truncated.
        try (InputStream in = context.getContentResolver().openInputStream(uri)) {
            if (in == null || in.read() != -1) throw new IOException("expected a new document");
        }
        send(context, uri, expected);
    }

    static void send(Context context, Uri uri, String expected) throws Exception {
        document(uri);
        File file = output(context);
        if (!Files.isRegularFile(file.toPath(), LinkOption.NOFOLLOW_LINKS))
            throw new IOException("missing export");
        try (InputStream in = new FileInputStream(file);
             OutputStream out = context.getContentResolver().openOutputStream(uri, "wt")) {
            if (out == null || !expected.equals(copy(in, out))) throw new IOException("export changed");
        }
        try (InputStream in = context.getContentResolver().openInputStream(uri)) {
            if (!expected.equals(copy(in, null))) throw new IOException("document verification failed");
        }
    }

    private Archive() {}
}
