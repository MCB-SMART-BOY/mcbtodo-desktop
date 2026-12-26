package dev.gpui.mobile;

import android.Manifest;
import android.app.Activity;
import android.app.Application;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.util.LongSparseArray;

/** One local status notification for all GPUI views. Only the main thread owns state. */
public final class WorkNotifications extends Application
        implements Application.ActivityLifecycleCallbacks {
    private static final int ID = 1;
    private static final String CHANNEL = "local-work";
    private static final int IDLE = 0, WAITING = 1, CHECK_RECEIPT = 2;
    private final Handler main = new Handler(Looper.getMainLooper());
    private final LongSparseArray<Integer> states = new LongSparseArray<>();
    private final Runnable publish = this::publishStatus;
    private NotificationManager manager;
    private int visibleActivities;
    private boolean background;
    private int status;

    @Override public void onCreate() {
        super.onCreate();
        manager = getSystemService(NotificationManager.class);
        // A previous process could have died before observing completion.
        manager.cancel(ID);
        registerActivityLifecycleCallbacks(this);
    }

    void report(long view, int state) {
        if (state < IDLE || state > CHECK_RECEIPT) return;
        main.post(() -> {
            if (state == IDLE) states.remove(view);
            else states.put(view, state);
            update();
        });
    }

    private void update() {
        int next = IDLE;
        if (background) {
            for (int i = 0; i < states.size(); i++) next = Math.max(next, states.valueAt(i));
        }
        // Repeated progress reports must not restart the delay.
        if (next == status) return;
        main.removeCallbacks(publish);
        if (next != CHECK_RECEIPT) manager.cancel(ID);
        status = next;
        if (status == WAITING) main.postDelayed(publish, 2000);
        if (status == CHECK_RECEIPT) publishStatus();
    }

    private void publishStatus() {
        if (!background || status == IDLE || !manager.areNotificationsEnabled()) return;
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED) return;
        boolean review = status == CHECK_RECEIPT;
        NotificationChannel channel = new NotificationChannel(
                CHANNEL, "本地操作与回执", NotificationManager.IMPORTANCE_LOW);
        manager.createNotificationChannel(channel);
        // This is equivalent to tapping the launcher. Never attach a command or work data.
        Intent open = new Intent(this, GpuiActivity.class).setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        PendingIntent tap = PendingIntent.getActivity(this, 0, open, PendingIntent.FLAG_IMMUTABLE);
        Notification notification = new Notification.Builder(this, CHANNEL)
                .setSmallIcon(review ? android.R.drawable.stat_sys_warning
                        : android.R.drawable.stat_notify_sync_noanim)
                .setContentTitle(review ? "有操作待核对回执" : "正在等待本地操作完成")
                .setContentText(review ? "结果尚未确认，不会自动重发。点按打开工作台。"
                        : "点按返回工作台查看进度。")
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setContentIntent(tap).setOnlyAlertOnce(true).setAutoCancel(true).build();
        try {
            manager.notify(ID, notification);
        } catch (SecurityException ignored) {
            // Permission can change between the check and notify().
        }
    }

    @Override public void onActivityStarted(Activity activity) {
        visibleActivities++;
        background = false;
        update();
    }

    @Override public void onActivityStopped(Activity activity) {
        if (--visibleActivities == 0 && !activity.isChangingConfigurations()) {
            background = true;
            update();
        }
    }

    @Override public void onActivityCreated(Activity activity, Bundle state) {}
    @Override public void onActivityResumed(Activity activity) {}
    @Override public void onActivityPaused(Activity activity) {}
    @Override public void onActivitySaveInstanceState(Activity activity, Bundle state) {}
    @Override public void onActivityDestroyed(Activity activity) {}
}
