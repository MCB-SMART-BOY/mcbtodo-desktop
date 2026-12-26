package dev.gpui.mobile;

import android.Manifest;
import android.app.AlertDialog;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.os.Build;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.Surface;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.widget.FrameLayout;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.system.ErrnoException;
import android.util.Log;
import android.widget.TextView;
import android.widget.Toast;

/** One process-lived GPUI application can use successive Android surfaces. */
public final class GpuiActivity extends GpuiInputActivity implements SurfaceHolder.Callback {
    private native void nativeStart(String filesDir, boolean create);
    private native void nativeActive(boolean active);
    private native void nativeSurface(Surface surface, float density);
    private native boolean nativeTouch(int action, int id, float x, float y);
    private native void nativeKey(int key, int action, int metaState);
    // All SurfaceHolder callbacks run on the Java UI thread. During task
    // replacement an outgoing Activity can outlive its successor for a few frames.
    private static long current;
    private static boolean attached;
    private static String startupFailure;
    private long generation;
    private boolean started;

    private boolean ownsWindow() {
        return started && generation == current;
    }

    private void releaseSurface() {
        if (attached) {
            nativeSurface(null, 0);
            attached = false;
        }
    }

    // Desktop's Close command should leave the mobile task and keep the
    // process-lived window available when the user returns.
    public void gpuiBackground() {
        runOnUiThread(() -> {
            if (ownsWindow() && !isDestroyed()) moveTaskToBack(true);
        });
    }

    /** JNI (JI)V. A GPUI view can outlive its original Android surface. */
    public void gpuiWorkState(long view, int state) {
        ((WorkNotifications) getApplication()).report(view, state);
    }

    /** Open the system picker only after explicit confirmation in our private Activity. */
    public void gpuiBackup() {
        runOnUiThread(() -> {
            if (!ownsWindow() || isFinishing() || isDestroyed() || !hasWindowFocus()) return;
            startActivity(new android.content.Intent(this, BackupActivity.class));
        });
    }

    /** JNI ()V. Only the user's explicit notification action calls this. */
    public void gpuiRequestNotifications() {
        runOnUiThread(() -> {
            if (!ownsWindow() || isFinishing() || isDestroyed() || !hasWindowFocus()) return;
            if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                    != PackageManager.PERMISSION_GRANTED
                    && !getPreferences(MODE_PRIVATE).getBoolean("asked_notifications", false)) {
                getPreferences(MODE_PRIVATE).edit().putBoolean("asked_notifications", true).apply();
                requestPermissions(new String[]{Manifest.permission.POST_NOTIFICATIONS}, 1001);
                return;
            }
            try {
                startActivity(new android.content.Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                        .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, getPackageName()));
            } catch (android.content.ActivityNotFoundException | SecurityException unavailable) {
                Toast.makeText(this, "请在系统设置中管理本应用的通知。", Toast.LENGTH_LONG).show();
            }
        });
    }

    private AlertDialog errorDialog;

    @Override protected void onCreate(Bundle state) {
        // The superclass loads the cdylib.
        // Do this once per process, including when Android recreates the Activity.
        ErrnoException failure = null;
        try {
            Archive.configure(this);
        } catch (ErrnoException error) {
            Log.e("mcbtodo-desktop", "Cannot set app environment", error);
            failure = error;
        }
        super.onCreate(state);
        if (failure != null) {
            gpuiStartupError("无法设置本地工作区环境。\n" + failure.getMessage());
            return;
        }
        // Android can restore this private Activity from Recents after killing
        // the process. A notification can also go directly to this Activity.
        if (!UpgradeActivity.prepared()) {
            startActivity(new android.content.Intent(this, UpgradeActivity.class));
            finish();
            return;
        }
        FrameLayout root = new FrameLayout(this);
        SurfaceView surface = new SurfaceView(this);
        root.addView(surface, new FrameLayout.LayoutParams(-1, -1));
        if (Build.VERSION.SDK_INT >= 30) {
            getWindow().setDecorFitsSystemWindows(false);
            root.setOnApplyWindowInsetsListener((view, insets) -> {
                int types = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout()
                        | WindowInsets.Type.ime();
                android.graphics.Insets edge = insets.getInsets(types);
                view.setPadding(edge.left, edge.top, edge.right, edge.bottom);
                return insets;
            });
            WindowInsetsController controller = getWindow().getInsetsController();
            if (controller != null) {
                int status = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS;
                controller.setSystemBarsAppearance(status, status);
            }
        }
        try {
            generation = ++current;
            releaseSurface();
            nativeStart(getFilesDir().getAbsolutePath(), UpgradeActivity.createRequested());
            started = true;
        } catch (RuntimeException error) {
            gpuiStartupError("GPUI 初始化失败。\n" + error.getMessage());
            return;
        }
        if (startupFailure != null) {
            gpuiStartupError(startupFailure);
            return;
        }
        surface.getHolder().addCallback(this);
        surface.setOnTouchListener((view, event) -> {
            if (!ownsWindow()) return false;
            int action = event.getActionMasked();
            boolean single = action == MotionEvent.ACTION_POINTER_DOWN || action == MotionEvent.ACTION_POINTER_UP;
            boolean handled = false;
            for (int i = 0; i < event.getPointerCount(); i++) {
                if (single && i != event.getActionIndex()) continue;
                handled |= nativeTouch(action, event.getPointerId(i), event.getX(i), event.getY(i));
            }
            return handled;
        });
        setContentView(root);
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {
        if (ownsWindow() && holder.getSurface().isValid()) {
            nativeSurface(holder.getSurface(), getResources().getDisplayMetrics().density);
            attached = true;
        }
    }

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        if (width > 0 && height > 0) surfaceCreated(holder);
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        if (ownsWindow()) releaseSurface();
    }

    @Override protected void onResume() {
        super.onResume();
        if (ownsWindow()) nativeActive(true);
    }

    @Override protected void onPause() {
        if (ownsWindow()) nativeActive(false);
        super.onPause();
    }

    @Override public boolean dispatchKeyEvent(KeyEvent event) {
        int code = event.getKeyCode();
        if (!ownsWindow() || event.isSystem() || code == KeyEvent.KEYCODE_BACK
                || event.getAction() == KeyEvent.ACTION_MULTIPLE) {
            return super.dispatchKeyEvent(event);
        }
        nativeKey(code, event.getAction(), event.getMetaState());
        return true;
    }

    /** Rust reports launch and workspace errors through this JNI method. */
    public void gpuiStartupError(String message) {
        runOnUiThread(() -> {
            if (isFinishing() || isDestroyed() || errorDialog != null) return;
            startupFailure = message;
            errorDialog = new AlertDialog.Builder(this)
                .setTitle("mcbtodo Desktop 启动失败")
                .setMessage(message)
                .setCancelable(false)
                .setNeutralButton("复制详情", null)
                .setPositiveButton("关闭", (dialog, which) -> finishAndRemoveTask())
                .show();
            TextView detail = errorDialog.findViewById(android.R.id.message);
            if (detail != null) detail.setTextIsSelectable(true);
            errorDialog.getButton(AlertDialog.BUTTON_NEUTRAL).setOnClickListener(view -> {
                GpuiClipboard.setText(this, message);
                Toast.makeText(this, "已复制错误详情", Toast.LENGTH_SHORT).show();
            });
        });
    }

    // Keep the NativeActivity and its render loop alive when leaving the
    // root task on older OS versions, matching Android 12+ Home behavior.
    @Override public void onBackPressed() {
        if (android.os.Build.VERSION.SDK_INT < 31 && isTaskRoot() && moveTaskToBack(true)) return;
        super.onBackPressed();
    }

    @Override protected void onDestroy() {
        if (errorDialog != null) {
            errorDialog.dismiss();
            errorDialog = null;
        }
        super.onDestroy();
    }
}
