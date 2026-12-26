package io.github.mcbsmartboy.mcbtodo.imefixture;

import android.inputmethodservice.InputMethodService;
import android.text.InputType;
import android.view.Gravity;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.TextView;

/** Fixed output only, for the disposable Android Desktop test VM. */
public final class TestIme extends InputMethodService {
    private static final String LAB = "io.github.mcbsmartboy.mcbtodo.desktop.lab";
    private static final String TEXT = "安卓排程验证";
    private static final String PLUS = TEXT + "🙂";

    @Override public boolean onEvaluateFullscreenMode() { return false; }
    @Override public boolean onEvaluateInputViewShown() { return true; }

    @Override public View onCreateInputView() {
        LinearLayout panel = new LinearLayout(this);
        panel.setOrientation(LinearLayout.VERTICAL);
        panel.setBackgroundColor(0xffe8ebf5);
        panel.setPadding(dp(6), dp(5), dp(6), dp(20));
        TextView title = new TextView(this);
        title.setText("仅限 Desktop Lab · " + TEXT + " · 加号附带 🙂");
        title.setTextColor(0xff24314e);
        title.setGravity(Gravity.CENTER);
        title.setTextSize(13);
        panel.addView(title, -1, dp(30));
        LinearLayout row = new LinearLayout(this);
        panel.addView(row, -1, dp(60));
        button(row, "预编辑", TEXT, true);
        button(row, "确认", TEXT, false);
        button(row, "预编辑+", PLUS, true);
        button(row, "确认+", PLUS, false);
        return panel;
    }

    private int dp(int n) { return Math.round(n * getResources().getDisplayMetrics().density); }

    private void button(LinearLayout row, String label, String text, boolean composing) {
        Button button = new Button(this);
        button.setText(label);
        button.setTextSize(14);
        button.setPadding(0, 0, 0, 0);
        button.setOnClickListener(view -> {
            EditorInfo editor = getCurrentInputEditorInfo();
            if (editor == null || !LAB.equals(editor.packageName)) return;
            if ((editor.inputType & InputType.TYPE_MASK_CLASS) != InputType.TYPE_CLASS_TEXT) return;
            int kind = editor.inputType & InputType.TYPE_MASK_VARIATION;
            if (kind == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                kind == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
                kind == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD) return;
            InputConnection target = getCurrentInputConnection();
            if (target == null) return;
            if (composing) target.setComposingText(text, 1);
            else target.commitText(text, 1);
        });
        row.addView(button, new LinearLayout.LayoutParams(0, -1, 1f));
    }
}
