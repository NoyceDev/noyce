package dev.noyce.sample;

import android.app.Activity;
import android.os.Bundle;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;

public class MainActivity extends Activity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        LinearLayout layout = new LinearLayout(this);
        layout.setOrientation(LinearLayout.VERTICAL);

        TextView title = new TextView(this);
        title.setText("Noyce Sample");
        layout.addView(title);

        EditText input = new EditText(this);
        input.setHint("Type here");
        layout.addView(input);

        Button crashBtn = new Button(this);
        crashBtn.setText("Crash App");
        crashBtn.setOnClickListener(v -> {
            throw new RuntimeException("Intentional sample crash");
        });
        layout.addView(crashBtn);

        setContentView(layout);
    }
}
