package org.rustydroid.demo.network;

import android.app.Activity;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.view.View;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.TextView;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.HttpURLConnection;
import java.net.URL;

public final class MainActivity extends Activity implements View.OnClickListener, Runnable {
    private EditText endpoint, payload;
    private TextView result;
    private Handler main;
    private String requestUrl, requestMethod, requestBody;

    @Override public void onCreate(Bundle saved) {
        super.onCreate(saved);
        main = new Handler(Looper.getMainLooper());
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(1);
        root.setPadding(16, 16, 16, 16);
        endpoint = new EditText(this);
        endpoint.setId(R.id.endpoint);
        endpoint.setText("http://127.0.0.1/");
        root.addView(endpoint, new LinearLayout.LayoutParams(-1, -2));
        payload = new EditText(this);
        payload.setId(R.id.payload);
        payload.setText("request");
        root.addView(payload, new LinearLayout.LayoutParams(-1, -2));
        Button get = new Button(this);
        get.setId(R.id.get);
        get.setText("GET");
        get.setOnClickListener(this);
        root.addView(get, new LinearLayout.LayoutParams(-1, -2));
        Button post = new Button(this);
        post.setId(R.id.post);
        post.setText("POST");
        post.setOnClickListener(this);
        root.addView(post, new LinearLayout.LayoutParams(-1, -2));
        result = new TextView(this);
        result.setId(R.id.result);
        result.setText("Ready");
        root.addView(result, new LinearLayout.LayoutParams(-1, -2));
        setContentView(root);
    }

    @Override public void onClick(View view) {
        requestUrl = endpoint.getText().toString();
        requestBody = payload.getText().toString();
        requestMethod = view.getId() == R.id.post ? "POST" : "GET";
        result.setText("Loading");
        new Thread(this).start();
    }

    @Override public void run() {
        final String response = fetch(requestUrl, requestMethod, requestBody);
        main.post(new Runnable() {
            @Override public void run() { result.setText(response); }
        });
    }

    public static int runtimeSdk() { return android.os.Build.VERSION.SDK_INT; }

    public static int networkPolicy() {
        android.security.NetworkSecurityPolicy policy = android.security.NetworkSecurityPolicy.getInstance();
        return (policy.isCleartextTrafficPermitted() ? 1 : 0)
            | (policy.isCleartextTrafficPermitted("127.0.0.1") ? 2 : 0)
            | (policy.isCleartextTrafficPermitted("localhost") ? 4 : 0)
            | (policy.isCleartextTrafficPermitted("other.example.test") ? 8 : 0);
    }

    public static boolean localhostCleartextPermitted() {
        return android.security.NetworkSecurityPolicy.getInstance()
            .isCleartextTrafficPermitted("localhost");
    }

    public static String fetch(String endpoint, String method, String payload) {
        HttpURLConnection connection = null;
        try {
            connection = (HttpURLConnection) new URL(endpoint).openConnection();
            connection.setConnectTimeout(2000);
            connection.setReadTimeout(2000);
            connection.setRequestMethod(method);
            connection.setRequestProperty("X-RustyDroid-Probe", "dex");
            if ("POST".equals(method)) {
                connection.setDoOutput(true);
                OutputStream output = connection.getOutputStream();
                output.write(payload.getBytes("UTF-8"));
                output.close();
            }
            int status = connection.getResponseCode();
            InputStream input = status >= 400 ? connection.getErrorStream() : connection.getInputStream();
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            if (input != null) {
                byte[] buffer = new byte[256];
                int count;
                while ((count = input.read(buffer, 0, buffer.length)) != -1) {
                    bytes.write(buffer, 0, count);
                    if (bytes.size() > 4096) throw new java.io.IOException("response limit");
                }
                input.close();
            }
            return "HTTP " + status + " " + bytes.toString("UTF-8");
        } catch (Exception error) {
            return "ERROR " + error.getClass().getName();
        } finally {
            if (connection != null) connection.disconnect();
        }
    }
}
