package dev.gpui.mobile;

import android.app.Activity;
import android.app.AlertDialog;
import android.content.Intent;
import android.os.Bundle;
import android.view.WindowManager;
import android.widget.TextView;

import java.util.concurrent.Executors;
import java.util.concurrent.Executor;
import org.json.JSONObject;

/** One migration queue per process, including Activity replacement. */
abstract class TransferActivity extends Activity {
    private static final Executor IO = Executors.newSingleThreadExecutor(
            job -> new Thread(null, job, "workspace-transfer", 16L * 1024 * 1024));
    private AlertDialog current;
    boolean picking;
    private boolean restoredPicker;
    private boolean busy;
    private Runnable deferred;
    private boolean resumed;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        restoredPicker = picking = state != null && state.getBoolean("picking");
    }

    @Override protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        state.putBoolean("picking", picking);
    }

    @Override protected void onResume() {
        super.onResume();
        resumed = true;
        // A restored document picker normally delivers before onResume. If
        // it vanished with the old process, return to a real prompt.
        if (restoredPicker && picking) onActivityResult(1, RESULT_CANCELED, null);
        restoredPicker = false;
        Runnable delivery = deferred;
        deferred = null;
        if (delivery != null) delivery.run();
    }

    @Override protected void onPause() {
        resumed = false;
        super.onPause();
    }

    @Override protected void onDestroy() {
        if (current != null) current.dismiss();
        super.onDestroy();
    }

    void show(AlertDialog.Builder builder) {
        if (current != null) current.dismiss();
        current = builder.setOnCancelListener(dialog -> finish()).create();
        current.getWindow().addFlags(WindowManager.LayoutParams.FLAG_SECURE);
        current.show();
        TextView text = current.findViewById(android.R.id.message);
        if (text != null) text.setTextIsSelectable(true);
    }

    interface Job { Runnable run() throws Exception; }
    abstract void failed(String detail);

    void work(Job job) {
        if (busy || isFinishing() || isDestroyed()) return;
        busy = true;
        show(new AlertDialog.Builder(this).setTitle("mcbtodo").setMessage("正在核对本机工作区…")
                .setCancelable(false));
        IO.execute(() -> {
            Runnable action;
            try {
                action = job.run();
            } catch (Exception | LinkageError error) {
                // Do not log preferences, document names, requests, or tokens.
                action = () -> failed("无法读取或验证本机数据。请保留原应用与文件，检查可用空间后重试。");
            }
            Runnable delivery = action;
            runOnUiThread(() -> {
                if (isDestroyed() || isFinishing()) return;
                busy = false;
                if (resumed) delivery.run();
                else deferred = delivery;
            });
        });
    }

    JSONObject dispatch(String operation, String token) throws Exception {
        Archive.configure(this);
        System.loadLibrary("mcbtodo_desktop");
        String request = Archive.request(this, operation, token).toString();
        return new JSONObject(UpgradeActivity.nativePrepare(getFilesDir().getAbsolutePath(), request));
    }

    void pick(Intent intent) {
        picking = true;
        try {
            startActivityForResult(intent.addCategory(Intent.CATEGORY_OPENABLE), 1);
        } catch (RuntimeException error) {
            picking = false;
            failed("无法打开系统文件选择器。请保留原应用及数据。");
        }
    }
}
