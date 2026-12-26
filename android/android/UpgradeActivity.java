package dev.gpui.mobile;

import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import org.json.JSONObject;

/** Never start the render thread until the selected workspace is accounted for. */
public final class UpgradeActivity extends TransferActivity {
    static native String nativePrepare(String filesDir, String request);
    private static boolean ready;
    private static boolean create;
    static boolean prepared() { return ready; }
    static boolean createRequested() { return create; }

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (ready) enter(create);
        else if (!picking) prepare();
    }

    private void enter(boolean fresh) {
        ready = true;
        create = fresh;
        startActivity(new Intent(this, GpuiActivity.class));
        finish();
    }

    private void prepare() { work(() -> check("prepare", null, null)); }

    private Runnable check(String operation, String token, String digest) throws Exception {
        JSONObject result = dispatch(operation, token);
        if (!result.getBoolean("ok")) return () -> failed(result.optString("error"));
        String status = result.getString("status");
        switch (status) {
            case "ready":
                if (!operation.equals("confirm") && !operation.equals("prepare"))
                    throw new IOException("unexpected activation");
                return () -> enter(false);
            case "fresh":
                if (!operation.equals("prepare") && !operation.equals("cancel"))
                    throw new IOException("unexpected initialization");
                return this::choose;
            case "review":
                String message = result.getString("message");
                String nonce = result.getString("token");
                if (message.isEmpty() || nonce.isEmpty()) throw new IOException("incomplete review");
                boolean imported = result.optBoolean("imported");
                if (digest != null && (!imported || !digest.equals(result.getString("sha256"))))
                    throw new IOException("import changed");
                // The core has already durably published the review and its
                // candidate, including when resuming after process death.
                if (imported) Files.deleteIfExists(Archive.input(this).toPath());
                return () -> review(message, nonce, imported);
            default:
                throw new IOException("unsupported migration state");
        }
    }

    private void choose() {
        show(new AlertDialog.Builder(this).setTitle("开始使用 mcbtodo")
                .setMessage("本机尚未建立工作区。如需恢复正式版备份，或从预览版、Desktop Lab 迁入，请先选择「导入工作区」。已有工作区不能被导入覆盖。")
                .setPositiveButton("新建本地工作区", (d, b) -> enter(true))
                .setNegativeButton("导入工作区", (d, b) -> pick(new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .setType("*/*"))));
    }

    private void review(String message, String token, boolean imported) {
        AlertDialog.Builder dialog = new AlertDialog.Builder(this)
                .setTitle(imported ? "核对导入副本" : "核对旧版工作区")
                .setMessage(message)
                .setPositiveButton("确认使用副本", (d, b) -> work(() -> check("confirm", token, null)))
                .setNegativeButton("稍后核对", (d, b) -> finish());
        if (imported) dialog.setNeutralButton("取消导入", (d, b) ->
                work(() -> check("cancel", token, null)));
        show(dialog);
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request != 1 || !picking) return;
        picking = false;
        if (result != RESULT_OK || data == null) { prepare(); return; }
        Uri uri = data.getData();
        work(() -> {
            // A picker can span a process restart. Recheck before staging.
            JSONObject check = dispatch("prepare", null);
            if (!check.getBoolean("ok") || !"fresh".equals(check.getString("status")))
                return this::prepare;
            String digest = Archive.receive(this, uri);
            try {
                return check("import", null, digest);
            } finally {
                // The validator has already retained or rejected the private
                // preview. No operation here modifies the original document.
                Files.deleteIfExists(Archive.input(this).toPath());
            }
        });
    }

    @Override void failed(String detail) {
        AlertDialog.Builder dialog = new AlertDialog.Builder(this)
                .setTitle("工作区尚未打开").setMessage(detail)
                .setPositiveButton("重新核对", (d, b) -> prepare())
                .setNegativeButton("关闭", (d, b) -> finish());
        if (Files.isRegularFile(Archive.input(this).toPath(), LinkOption.NOFOLLOW_LINKS)) {
            dialog.setNeutralButton("放弃暂存文件", (d, b) -> show(new AlertDialog.Builder(this)
                    .setTitle("放弃未完成的导入？")
                    .setMessage("仅移除应用内的导入临时文件。请先确认你仍保留原导出文件。")
                    .setNegativeButton("保留", (a, i) -> finish())
                    .setPositiveButton("移除暂存", (a, i) -> work(() -> {
                        Files.delete(Archive.input(this).toPath());
                        return this::prepare;
                    }))));
        }
        show(dialog);
    }
}
