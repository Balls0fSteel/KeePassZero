package app.vaultbadger.fillclient

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import android.text.Editable
import android.text.TextWatcher
import android.view.View
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import android.widget.Button
import android.widget.EditText
import android.widget.TextView

/** A login form of an app. The state line shows the values, as the test cannot see a password. */
class LoginActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(R.layout.login)
        // Some apps give a hint that is null. Android passes it on as it is.
        findViewById<View>(R.id.user).setAutofillHints(null, "username")
        intent.getStringExtra("passwordOnly")?.let { hint ->
            findViewById<View>(R.id.user).visibility = View.GONE
            findViewById<View>(R.id.code).visibility = View.GONE
            findViewById<View>(R.id.password).setAutofillHints(hint)
        }
        val fields = listOf(R.id.user, R.id.password, R.id.code).map { findViewById<EditText>(it) }
        val state = findViewById<TextView>(R.id.state)
        val watcher = object : TextWatcher {
            override fun afterTextChanged(text: Editable) {
                state.text = "state:" + fields.joinToString("|") { it.text }
            }
            override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) = Unit
        }
        fields.forEach { it.addTextChangedListener(watcher) }
        findViewById<Button>(R.id.submit).setOnClickListener {
            startActivity(Intent(this, DoneActivity::class.java))
            finish()
        }
    }
}

/** What a site shows after the login: the form is gone, so Android offers to save. */
class DoneActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContentView(TextView(this).apply { text = "Signed in" })
    }
}

/** A login page in a web view, answered here for any address: no network is used. */
class WebLoginActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val page = """<html><meta name="viewport" content="width=device-width"><body style="padding-top:120px">
            <form><input id="first" type="text" autocomplete="username" name="user" placeholder="User"><br>
            <input id="second" type="password" autocomplete="current-password" name="pw" placeholder="Password"></form>
            <p id="state"></p><script>
            setInterval(() => { const i = document.querySelectorAll('input');
              document.getElementById('state').textContent = 'state:' + i[0].value + '|' + i[1].value; }, 200);
            </script></body></html>"""
        val view = WebView(this)
        view.settings.javaScriptEnabled = true
        setContentView(view)
        val url = intent.getStringExtra("url")
        if (url == null) {
            // Without an address in its history an older web view does not name a site, as in some apps. Version 159 names the base address.
            view.loadDataWithBaseURL("https://example.com/", page, "text/html", "utf-8", null)
            return
        }
        view.webViewClient = object : WebViewClient() {
            override fun shouldInterceptRequest(view: WebView, request: WebResourceRequest) =
                WebResourceResponse("text/html", "utf-8", page.byteInputStream())
        }
        view.loadUrl(url)
    }
}
