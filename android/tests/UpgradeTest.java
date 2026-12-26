package dev.gpui.mobile;

import static org.junit.Assert.*;
import android.app.AlertDialog;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.net.Uri;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.File;
import java.nio.file.Files;
import java.nio.charset.StandardCharsets;
import java.util.UUID;
import org.json.JSONObject;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.RuntimeEnvironment;
import org.robolectric.annotation.Config;
import org.robolectric.annotation.ConscryptMode;
import org.robolectric.annotation.GraphicsMode;
import org.robolectric.shadows.ShadowAlertDialog;
import org.robolectric.shadows.ShadowLooper;
import static org.robolectric.shadow.api.Shadow.extract;
import org.robolectric.shadows.ShadowActivity;
import org.robolectric.shadows.ShadowContentResolver;

/** JVM Activity tests against the actual JNI migration entry and offline core.
 * MCB_LEGACY_FIXTURE runs a released native owner against a synthetic private path.
 * The started GPUI Intent is observed here. A real Surface requires device tests. */
@RunWith(RobolectricTestRunner.class)
@Config(sdk = 28, manifest = Config.NONE, qualifiers = "zh-rCN-w400dp-h800dp")
@ConscryptMode(ConscryptMode.Mode.OFF)
@GraphicsMode(GraphicsMode.Mode.LEGACY)
public class UpgradeTest {
    private final Context context = RuntimeEnvironment.getApplication();
    private final File files = context.getFilesDir();
    private final File vault = new File(files, ".mcbtodo/vault");
    private final SharedPreferences decisions = context.getSharedPreferences("decisions", 0);

    @org.junit.Before public void coldProcess() {
        org.robolectric.util.ReflectionHelpers.setStaticField(UpgradeActivity.class, "ready", false);
        org.robolectric.util.ReflectionHelpers.setStaticField(UpgradeActivity.class, "create", false);
        org.robolectric.util.ReflectionHelpers.setStaticField(Archive.class, "configured", false);
    }

    private static JSONObject old(File root, JSONObject command) throws Exception {
        Process process = new ProcessBuilder(System.getenv("MCB_LEGACY_FIXTURE"),
                root.getPath(), command.toString()).start();
        String reply = new String(process.getInputStream().readAllBytes(), StandardCharsets.UTF_8);
        assertEquals(0, process.waitFor());
        JSONObject value = new JSONObject(reply);
        assertTrue(value.getBoolean("ok"));
        return value;
    }

    private String legacy(File root, boolean committed) throws Exception {
        JSONObject board = old(root, new JSONObject().put("op", "list"));
        JSONObject request = new JSONObject().put("op", "add").put("title", "旧版工作 · 计划")
                .put("cursor", board.getString("cursor")).put("request_id", UUID.randomUUID().toString());
        if (committed) old(root, request);
        return request.toString();
    }

    private static AlertDialog prompt(String contains) throws Exception {
        for (int attempt = 0; attempt < 600; attempt++) {
            ShadowLooper.idleMainLooper();
            AlertDialog dialog = ShadowAlertDialog.getLatestAlertDialog();
            if (dialog != null && dialog.isShowing()
                    && String.valueOf(((ShadowAlertDialog) extract(dialog)).getMessage()).contains(contains)) return dialog;
            Thread.sleep(10);
        }
        AlertDialog last = ShadowAlertDialog.getLatestAlertDialog();
        fail("Expected " + contains + ", saw " + (last == null ? "no dialog"
                : ((ShadowAlertDialog) extract(last)).getMessage()));
        return null;
    }

    private void entered(UpgradeActivity gate) throws Exception {
        for (int attempt = 0; attempt < 400; attempt++) {
            ShadowLooper.idleMainLooper();
            Intent launch = ((ShadowActivity) extract(gate)).getNextStartedActivity();
            if (launch != null) {
                assertEquals(GpuiActivity.class.getName(), launch.getComponent().getClassName());
                return;
            }
            Thread.sleep(10);
        }
        fail("no GPUI launch");
    }

    private void checkLegacy(boolean committed) throws Exception {
        File original = new File(files, "workspace");
        String pending = legacy(original, committed);
        assertTrue(decisions.edit().putString("pending", pending).commit());
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        AlertDialog review = prompt(committed ? "与回执相符" : "未查到请求");
        assertTrue(String.valueOf(((ShadowAlertDialog) extract(review)).getMessage()).contains(pending));
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
        review.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        entered(gate);
        assertFalse(UpgradeActivity.createRequested());
        assertEquals(pending, decisions.getString("pending", null));
        assertTrue(new File(original, ".mcb/manifest.toml").isFile());
        assertTrue(new File(vault, ".mcb/manifest.toml").isFile());
        for (int i = 0; i < 2; i++) {
            JSONObject reply = gate.dispatch("prepare", null);
            assertEquals("ready", reply.getString("status"));
        }
        JSONObject report = new JSONObject(UpgradeActivity.nativePrepare(files.getPath(), "{\"op\":\"review\"}"));
        assertEquals(committed ? 1 : 0, report.getInt("count"));
        assertEquals(pending, report.getString("pending"));
    }

    @Test public void committedPending() throws Exception { checkLegacy(true); }
    @Test public void missingReceipt() throws Exception { checkLegacy(false); }

    @Test public void neverInitializeOverMissingHistory() throws Exception {
        assertTrue(decisions.edit().putString("acknowledged", UUID.randomUUID().toString()).commit());
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        prompt("请保留原应用");
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
    }

    @Test public void neverIgnoreMalformedPreference() throws Exception {
        assertTrue(decisions.edit().putInt("pending", 1).commit());
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        prompt("请保留原应用");
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
    }

    @Test public void wrongSelectionCannotInitialize() throws Exception {
        Files.writeString(new File(files, "workspace.selected").toPath(), "bad selection");
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        prompt("请保留原应用");
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
    }

    @Test public void reviewCannotApproveADifferentPendingRequest() throws Exception {
        String pending = legacy(new File(files, "workspace"), true);
        assertTrue(decisions.edit().putString("pending", pending).commit());
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        AlertDialog first = prompt("与回执相符");
        String edited = new JSONObject(pending).put("title", "换过内容").toString();
        assertTrue(decisions.edit().putString("pending", edited).commit());
        first.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        prompt("请保留原应用");
        assertFalse(vault.exists());
        assertEquals(edited, decisions.getString("pending", null));
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
    }

    @Test public void newInstallOffersImportBeforeCreation() throws Exception {
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        AlertDialog welcome = prompt("尚未建立工作区");
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
        welcome.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        entered(gate);
        assertTrue(UpgradeActivity.createRequested());
    }

    @Test public void labDocumentReviewSurvivesInterruptionAndCancellation() throws Exception {
        File lab = new File(files, "isolated-lab");
        assertTrue(lab.mkdir());
        File root = new File(lab, ".mcbtodo/vault");
        assertTrue(root.getParentFile().mkdir());
        Files.setPosixFilePermissions(root.getParentFile().toPath(),
                java.nio.file.attribute.PosixFilePermissions.fromString("rwx------"));
        legacy(root, true);
        System.loadLibrary("mcbtodo_desktop");
        JSONObject exported = new JSONObject(UpgradeActivity.nativePrepare(lab.getPath(), "{\"op\":\"export_lab\"}"));
        assertTrue(exported.getBoolean("ok"));
        byte[] bytes = Files.readAllBytes(new File(lab, "workspace.out.tar").toPath());
        Files.write(Archive.input(context).toPath(), bytes);
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        AlertDialog review = prompt(exported.getString("sha256"));
        assertFalse(vault.exists());
        review.getButton(AlertDialog.BUTTON_NEUTRAL).performClick();
        prompt("尚未建立工作区").getButton(AlertDialog.BUTTON_NEGATIVE).performClick();
        ShadowLooper.idleMainLooper();
        assertFalse(Archive.input(context).exists());
        Intent picker = ((ShadowActivity) extract(gate)).getNextStartedActivity();
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, picker.getAction());
        Uri uri = Uri.parse("content://test/document/second");
        ((ShadowContentResolver) extract(gate.getContentResolver())).registerInputStream(uri, new ByteArrayInputStream(bytes));
        gate.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
        prompt("实验版 .desktop.lab").getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        entered(gate);
        assertFalse(UpgradeActivity.createRequested());
        assertTrue(new File(vault, ".mcb/manifest.toml").isFile());
        assertTrue(new File(root, ".mcb/manifest.toml").isFile());
        assertFalse(Archive.input(context).exists());
    }

    @Test public void exportLabChecksTheSavedDocument() throws Exception {
        assertTrue(vault.getParentFile().mkdir());
        Files.setPosixFilePermissions(vault.getParentFile().toPath(),
                java.nio.file.attribute.PosixFilePermissions.fromString("rwx------"));
        legacy(vault, true);
        ExportActivity export = Robolectric.buildActivity(ExportActivity.class).setup().get();
        prompt("导出文件没有加密").getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        ShadowLooper.idleMainLooper();
        Intent picker = ((ShadowActivity) extract(export)).getNextStartedActivity();
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.getAction());
        Uri uri = Uri.parse("content://test/document/lab");
        ShadowContentResolver documents = extract(export.getContentResolver());
        ByteArrayOutputStream saved = new ByteArrayOutputStream();
        documents.registerOutputStream(uri, saved);
        documents.registerInputStreamSupplier(uri, () -> new ByteArrayInputStream(saved.toByteArray()));
        export.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
        AlertDialog done = prompt("SHA-256");
        byte[] archive = saved.toByteArray();
        assertTrue(archive.length > 0);
        String digest = Archive.copy(new ByteArrayInputStream(archive), null);
        assertTrue(String.valueOf(((ShadowAlertDialog) extract(done)).getMessage()).contains(digest));
        assertTrue(new File(vault, ".mcb/manifest.toml").isFile());
        documents.registerOutputStream(uri, new ByteArrayOutputStream());
        documents.registerInputStreamSupplier(uri, () -> new ByteArrayInputStream(new byte[]{42}));
        assertThrows(java.io.IOException.class, () -> Archive.send(export, uri, digest));
    }

    private BackupActivity startBackup() throws Exception {
        BackupActivity backup = Robolectric.buildActivity(BackupActivity.class).setup().get();
        prompt("文件未加密").getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        ShadowLooper.idleMainLooper();
        Intent picker = ((ShadowActivity) extract(backup)).getNextStartedActivity();
        assertEquals(Intent.ACTION_CREATE_DOCUMENT, picker.getAction());
        assertEquals("application/x-tar", picker.getType());
        assertEquals("mcbtodo-backup.tar", picker.getStringExtra(Intent.EXTRA_TITLE));
        return backup;
    }

    private byte[] saveBackup() throws Exception {
        BackupActivity backup = startBackup();
        ShadowContentResolver documents = extract(backup.getContentResolver());
        Uri uri = Uri.parse("content://test/document/backup");
        ByteArrayOutputStream saved = new ByteArrayOutputStream();
        documents.registerOutputStream(uri, saved);
        documents.registerInputStreamSupplier(uri, () -> new ByteArrayInputStream(saved.toByteArray()));
        backup.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
        AlertDialog done = prompt("SHA-256");
        byte[] bytes = saved.toByteArray();
        String message = String.valueOf(((ShadowAlertDialog) extract(done)).getMessage());
        assertTrue(message.contains("共 1 项工作"));
        assertTrue(message.contains(Archive.copy(new ByteArrayInputStream(bytes), null)));
        assertFalse(Archive.output(context).exists());
        done.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        ShadowLooper.idleMainLooper();
        return bytes;
    }

    @Test public void formalBackupIsVerifiedAndOnlyRestoresIntoFreshInstall() throws Exception {
        checkLegacy(true);
        byte[] bytes = saveBackup();
        String pending = decisions.getString("pending", null);
        String digest = Archive.copy(new ByteArrayInputStream(bytes), null);
        File manifest = new File(vault, ".mcb/manifest.toml");
        byte[] original = Files.readAllBytes(manifest.toPath());
        Files.write(Archive.input(context).toPath(), bytes);
        JSONObject refused = new JSONObject(UpgradeActivity.nativePrepare(files.getPath(),
                "{\"op\":\"import\",\"pending\":null}"));
        assertFalse(refused.getBoolean("ok"));
        assertArrayEquals(original, Files.readAllBytes(manifest.toPath()));
        Files.delete(Archive.input(context).toPath());

        // Move the two synthetic roots aside to model a new app sandbox.
        Files.move(vault.getParentFile().toPath(), new File(files, "first-install").toPath());
        Files.move(new File(files, "workspace").toPath(), new File(files, "old-library").toPath());
        assertTrue(decisions.edit().clear().commit());
        coldProcess();
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        prompt("恢复正式版备份").getButton(AlertDialog.BUTTON_NEGATIVE).performClick();
        ShadowLooper.idleMainLooper();
        assertEquals(Intent.ACTION_OPEN_DOCUMENT,
                ((ShadowActivity) extract(gate)).getNextStartedActivity().getAction());
        Uri uri = Uri.parse("content://test/document/restore");
        ShadowContentResolver documents = extract(gate.getContentResolver());
        documents.registerInputStream(uri, new ByteArrayInputStream(bytes));
        gate.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
        AlertDialog review = prompt("正式版备份");
        assertTrue(String.valueOf(((ShadowAlertDialog) extract(review)).getMessage()).contains(digest));
        assertFalse(Archive.input(context).exists());
        assertFalse(vault.exists());
        assertNull(((ShadowActivity) extract(gate)).getNextStartedActivity());
        review.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        entered(gate);
        assertFalse(UpgradeActivity.createRequested());
        assertTrue(manifest.isFile());
        JSONObject report = new JSONObject(UpgradeActivity.nativePrepare(files.getPath(), "{\"op\":\"review\"}"));
        assertEquals(digest, report.getString("sha256"));
        assertEquals(1, report.getInt("count"));
        assertEquals(report.getJSONObject("source").getString("root"), report.getJSONObject("target").getString("root"));
        assertNotEquals(report.getJSONObject("source").getString("epoch"), report.getJSONObject("target").getString("epoch"));
        assertTrue(report.isNull("pending"));
        assertFalse(decisions.contains("pending"));
        assertEquals("ready", gate.dispatch("prepare", null).getString("status"));
        byte[] again = saveBackup();
        String id = new JSONObject(pending).getString("request_id");
        // The historical request must survive as read-only provenance in
        // the first tar entry. Finding a receipt in SQLite alone is insufficient.
        assertTrue(new String(again, 0, 100, StandardCharsets.US_ASCII).startsWith("android-handoff.json"));
        int length = Integer.parseInt(new String(again, 124, 12, StandardCharsets.US_ASCII).trim(), 8);
        assertTrue(new String(again, 512, length, StandardCharsets.UTF_8).contains(id));
    }

    @Test public void backupCancellationAndDocumentFailuresCannotReportSuccess() throws Exception {
        checkLegacy(true);
        BackupActivity cancelled = startBackup();
        cancelled.onActivityResult(1, android.app.Activity.RESULT_CANCELED, null);
        assertTrue(cancelled.isFinishing());
        assertFalse(Archive.output(context).exists());
        for (boolean existing : new boolean[]{true, false}) {
            BackupActivity backup = startBackup();
            ShadowContentResolver documents = extract(backup.getContentResolver());
            Uri uri = Uri.parse("content://test/document/failure-" + existing);
            ByteArrayOutputStream saved = new ByteArrayOutputStream();
            documents.registerOutputStream(uri, saved);
            documents.registerInputStreamSupplier(uri, () ->
                    new ByteArrayInputStream(existing || saved.size() != 0 ? new byte[]{42} : new byte[0]));
            backup.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
            prompt("不要使用未核对的文件").getButton(AlertDialog.BUTTON_NEGATIVE).performClick();
            ShadowLooper.idleMainLooper();
            assertEquals(existing, saved.size() == 0);
            assertFalse(Archive.output(context).exists());
        }
        assertTrue(new File(vault, ".mcb/manifest.toml").isFile());
        coldProcess();
        assertTrue(Robolectric.buildActivity(BackupActivity.class).setup().get().isFinishing());
    }

    // Optional fixtures produced by the two historical preview owners after a
    // restore, selection switch, and an acknowledged write on the selected copy.
    private void preview(String version) throws Exception {
        String samples = System.getenv("MCB_PREVIEW_SAMPLES");
        org.junit.Assume.assumeNotNull(samples);
        byte[] archive = Files.readAllBytes(new File(samples, version + "-handoff.tar").toPath());
        UpgradeActivity gate = Robolectric.buildActivity(UpgradeActivity.class).setup().get();
        prompt("尚未建立工作区").getButton(AlertDialog.BUTTON_NEGATIVE).performClick();
        ShadowLooper.idleMainLooper();
        Intent picker = ((ShadowActivity) extract(gate)).getNextStartedActivity();
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, picker.getAction());
        Uri uri = Uri.parse("content://test/document/" + version);
        ShadowContentResolver documents = extract(gate.getContentResolver());
        documents.registerInputStream(uri, new ByteArrayInputStream(archive));
        gate.onActivityResult(1, android.app.Activity.RESULT_OK, new Intent().setData(uri));
        AlertDialog review = prompt("原生测试版 .preview");
        String message = String.valueOf(((ShadowAlertDialog) extract(review)).getMessage());
        assertTrue(message.contains(Archive.copy(new ByteArrayInputStream(archive), null)));
        assertTrue(message.contains("与回执相符"));
        assertFalse(vault.exists());
        review.getButton(AlertDialog.BUTTON_POSITIVE).performClick();
        entered(gate);
        JSONObject record = new JSONObject(UpgradeActivity.nativePrepare(files.getPath(), new JSONObject().put("op", "review").toString()));
        assertEquals(2, record.getInt("count"));
        assertTrue(record.getJSONObject("selection").getJSONObject("current").has("Copy"));
        assertEquals("Initial", record.getJSONObject("selection").getJSONArray("history").getString(0));
        assertEquals("ready", gate.dispatch("prepare", null).getString("status"));
        assertFalse(Archive.input(context).exists());
    }

    @Test public void previewPhase3() throws Exception { preview("phase3"); }
    @Test public void previewPhase4() throws Exception { preview("phase4"); }
}
