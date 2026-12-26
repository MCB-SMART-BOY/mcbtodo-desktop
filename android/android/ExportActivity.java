package dev.gpui.mobile;

import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import org.json.JSONObject;

/** Installed only as an update signed by the original Lab publisher. */
public final class ExportActivity extends TransferActivity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (!picking) prompt();
    }

    private void prompt() {
        show(new AlertDialog.Builder(this).setTitle("迁出 mcbtodo Lab 工作区")
                .setMessage("将核对并导出本机工作区，原库会保留。导出文件没有加密，请选择可信的本地位置。导出后，在正式版首次打开时选择「导入工作区」。")
                .setPositiveButton("选择保存位置", (d, b) -> pick(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .setType("application/x-tar").putExtra(Intent.EXTRA_TITLE, "mcbtodo-lab.tar")))
                .setNegativeButton("关闭", (d, b) -> finish()));
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request != 1 || !picking) return;
        picking = false;
        if (result != RESULT_OK || data == null) { prompt(); return; }
        Uri uri = data.getData();
        work(() -> {
            JSONObject answer = dispatch("export_lab", null);
            if (!answer.getBoolean("ok")) return () -> failed(answer.optString("error"));
            String digest = answer.getString("sha256");
            Archive.send(this, uri, digest);
            return () -> show(new AlertDialog.Builder(this).setTitle("已回读并核对导出文件")
                    .setMessage("请先在正式版核对工作区，再决定是否保留 Lab。\n\nSHA-256\n" + digest)
                    .setPositiveButton("关闭", (d, b) -> finish()));
        });
    }

    @Override void failed(String detail) {
        show(new AlertDialog.Builder(this).setTitle("未能确认导出").setMessage(detail)
                .setPositiveButton("重试", (d, b) -> prompt()).setNegativeButton("关闭", (d, b) -> finish()));
    }
}
