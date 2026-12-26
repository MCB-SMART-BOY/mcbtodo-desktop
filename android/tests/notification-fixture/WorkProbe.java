package dev.gpui.mobile;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.Notification;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Intent;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.service.notification.StatusBarNotification;
import android.util.Log;

public final class WorkProbe extends Instrumentation {
    private static final long A = 11L, B = A + (1L << 32);
    private static final String WAIT = "正在等待本地操作完成", CHECK = "有操作待核对回执";
    private WorkNotifications app;
    private NotificationManager manager;
    private boolean denied;
    private int steps;

    @Override public void onCreate(Bundle args) {
        super.onCreate(args);
        denied = args != null && "denied".equals(args.getString("mode"));
        start();
    }

    private void step(String description) {
        Bundle progress = new Bundle();
        progress.putString("phase", (++steps) + " " + description);
        sendStatus(1, progress);
    }

    private static void check(boolean condition, String problem) {
        if (!condition) throw new AssertionError(problem);
    }

    private Intent launcher() {
        return new Intent(app, GpuiActivity.class).setAction(Intent.ACTION_MAIN)
                .addCategory(Intent.CATEGORY_LAUNCHER).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
    }

    private void visible(boolean expected) {
        if (expected) {
            app.startActivity(launcher());
        } else {
            boolean[] moved = new boolean[1];
            runOnMainSync(() -> {
                GpuiActivity activity = GpuiActivity.visible;
                moved[0] = activity != null && activity.moveTaskToBack(true);
            });
            check(moved[0], "Could not move test task to the background");
        }
        long deadline = SystemClock.elapsedRealtime() + 20000;
        while ((GpuiActivity.visible != null) != expected) {
            check(SystemClock.elapsedRealtime() < deadline, "Activity visibility timeout: " + expected);
            SystemClock.sleep(50);
        }
        runOnMainSync(() -> {});
    }

    private void report(long view, int state) {
        app.report(view, state); // from instrumentation thread, just as JNI can run off-main
        runOnMainSync(() -> {});
    }

    private String read() {
        StatusBarNotification[] active = manager.getActiveNotifications();
        if (active.length == 0) return "";
        check(active.length == 1, "Expected one aggregate, got " + active.length);
        StatusBarNotification item = active[0];
        Notification n = item.getNotification();
        check(app.getPackageName().equals(item.getPackageName()), "Unexpected package");
        check("local-work".equals(n.getChannelId()), "Unexpected channel");
        check(n.actions == null || n.actions.length == 0, "Notification exposed an action");
        PendingIntent open = PendingIntent.getActivity(app, 0, launcher(),
                PendingIntent.FLAG_NO_CREATE | PendingIntent.FLAG_IMMUTABLE);
        check(open != null && open.equals(n.contentIntent), "Tap does not match the launcher");
        if (Build.VERSION.SDK_INT >= 31) check(open.isImmutable(), "Mutable launch intent");
        String title = String.valueOf(n.extras.getCharSequence(Notification.EXTRA_TITLE));
        String body = String.valueOf(n.extras.getCharSequence(Notification.EXTRA_TEXT));
        check(WAIT.equals(title) || CHECK.equals(title), "Unexpected title: " + title);
        if (CHECK.equals(title)) check(body.contains("不会自动重发"), "Missing no-resend notice");
        return title;
    }

    private void expect(String expected) {
        long deadline = SystemClock.elapsedRealtime() + 10000;
        String seen;
        while (!(seen = read()).equals(expected)) {
            check(SystemClock.elapsedRealtime() < deadline, "Expected [" + expected + "], saw [" + seen + "]");
            SystemClock.sleep(70);
        }
    }

    private void quiet(long millis) {
        long until = SystemClock.elapsedRealtime() + millis;
        do {
            String seen = read();
            check(seen.isEmpty(), "Unexpected notification: " + seen);
            SystemClock.sleep(75);
        } while (SystemClock.elapsedRealtime() < until);
    }

    private void verify() {
        app = (WorkNotifications) getTargetContext().getApplicationContext();
        manager = app.getSystemService(NotificationManager.class);
        check(manager.areNotificationsEnabled() != denied, "Check fixture POST_NOTIFICATIONS grant and mode");
        visible(true);
        report(A, 1);
        report(B, 2);
        quiet(2200);
        step("foreground hides waiting and uncertain operations");
        if (denied) {
            visible(false);
            quiet(750);
            report(B, 0);
            quiet(2400);
            report(A, 0);
            visible(true);
            step("permission denied: neither state posts, app remains usable");
            return;
        }
        report(B, 1);
        visible(false);
        quiet(900);
        report(A, 0);
        expect(WAIT);
        step("delayed background status for remaining 64-bit view");
        report(A, 2);
        expect(CHECK);
        report(B, 1);
        expect(CHECK);
        step("unknown receipt takes priority and explicitly disallows automatic resend");
        report(A, 0);
        expect("");
        expect(WAIT);
        step("clearing uncertain view leaves pending operation");
        visible(true);
        expect("");
        step("returning to foreground cancels");
        report(B, 2);
        visible(false);
        expect(CHECK);
        report(B, 0);
        expect("");
        step("idle in background cancels receipt notification");
        report(A, 1);
        quiet(400);
        report(A, 0);
        quiet(2200);
        step("short operations cancel delayed callback");
    }

    @Override public void onStart() {
        super.onStart();
        Bundle out = new Bundle();
        try {
            verify();
            out.putString("result", "PASS " + steps + " phases, mode=" + (denied ? "denied" : "granted"));
            finish(Activity.RESULT_OK, out);
        } catch (Throwable error) {
            out.putString("result", "FAIL after " + steps + " phases: " + Log.getStackTraceString(error));
            finish(Activity.RESULT_CANCELED, out);
        }
    }
}
