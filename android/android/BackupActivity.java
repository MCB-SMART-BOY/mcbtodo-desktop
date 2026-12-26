package dev.gpui.mobile;

import android.app.AlertDialog;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;

import java.io.IOException;
import java.nio.file.Files;
import org.json.JSONObject;

/** A private system-document flow entered only from the GPUI owner's menu. */
public final class BackupActivity extends TransferActivity {
    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        // A picker can outlive the process. Never export an old temporary
        // snapshot or open a second workspace owner to finish that request.
        if (!UpgradeActivity.prepared()) {
            picking = false;
            finish();
            return;
        }
        if (!picking) prompt();
    }

    private void prompt() {
        show(new AlertDialog.Builder(this).setTitle("备份本机工作区")
                .setMessage("保存整个本机工作区，包括已保存的工作、历史、回执、成员和授权记录、资源、工作区内文件，以及已有的迁移核对记录和旧请求原文。\n\n"
                        + "不包含未提交的界面草稿、应用设置或设备登录文件。请先核对待确认的操作。备份不会重发请求。\n\n"
                        + "文件未加密，最大 256 MiB。请在可信的本地位置新建文件，保存后将回读并核对摘要。")
                .setPositiveButton("选择保存位置", (d, b) -> pick(new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .setType("application/x-tar").putExtra(Intent.EXTRA_TITLE, "mcbtodo-backup.tar")))
                .setNegativeButton("取消", (d, b) -> finish()));
    }

    @Override protected void onActivityResult(int request, int result, Intent data) {
        if (request != 1 || !picking) return;
        picking = false;
        if (result != RESULT_OK || data == null) { finish(); return; }
        Uri uri = data.getData();
        work(() -> {
            JSONObject answer = dispatch("backup", null);
            if (!answer.getBoolean("ok")) return () -> failed(answer.optString("error"));
            try {
                String digest = answer.getString("sha256");
                int count = answer.getInt("count");
                if (count < 0 || !digest.matches("[0-9a-f]{64}"))
                    throw new IOException("invalid backup result");
                Archive.sendNew(this, uri, digest);
                return () -> show(new AlertDialog.Builder(this).setTitle("已回读并核对备份")
                        .setMessage("共 " + count + " 项工作。请另行保存摘要。全新安装时先选择「导入工作区」，核对摘要后再恢复。"
                                + "\n\nSHA-256\n" + digest)
                        .setPositiveButton("完成", (d, b) -> finish()));
            } finally {
                Files.deleteIfExists(Archive.output(this).toPath());
            }
        });
    }

    @Override void failed(String detail) {
        show(new AlertDialog.Builder(this).setTitle("未能确认备份")
                .setMessage(detail + "\n\n请保留本机工作区。不要使用未核对的文件，重试时请另建新文件。")
                .setPositiveButton("重试", (d, b) -> prompt()).setNegativeButton("关闭", (d, b) -> finish()));
    }
}
