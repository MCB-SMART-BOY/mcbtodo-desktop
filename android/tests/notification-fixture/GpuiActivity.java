package dev.gpui.mobile;

import android.app.Activity;
import android.os.Bundle;
import android.widget.TextView;

// No native application or external input. Changes in visibility are real Android callbacks.
public final class GpuiActivity extends Activity {
    static volatile GpuiActivity visible;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        TextView label = new TextView(this);
        label.setText("Testing local work notifications");
        setContentView(label);
    }

    @Override protected void onStart() {
        super.onStart();
        visible = this;
    }

    @Override protected void onStop() {
        super.onStop();
        if (visible == this) visible = null;
    }
}
