package app.keepasszero.fillclient

import android.app.Activity
import android.os.Bundle
import android.os.Message
import android.os.Messenger
import android.util.Base64
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.CredentialManager
import androidx.credentials.GetCredentialRequest
import androidx.credentials.GetPasswordOption
import androidx.credentials.GetPublicKeyCredentialOption
import androidx.credentials.PasswordCredential
import androidx.credentials.PublicKeyCredential
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.GetCredentialException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

/** Makes the requests a site or app would make and sends the answer to the test. */
class CredentialActivity : Activity() {
    private val scope = CoroutineScope(Dispatchers.Main)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null && intent.hasExtra("action")) scope.launch { run() }
    }

    override fun onDestroy() {
        super.onDestroy()
        scope.cancel()
    }

    private suspend fun run() {
        val json = intent.getStringExtra("json")
        val origin = intent.getStringExtra("origin")
        val hash = intent.getStringExtra("hash")?.let { Base64.decode(it, Base64.URL_SAFE) }
        val manager = CredentialManager.create(this)
        val answer = Bundle()
        try {
            when (intent.getStringExtra("action")) {
                "create-passkey" -> {
                    val request = CreatePublicKeyCredentialRequest(json!!, hash, false, origin)
                    val made = manager.createCredential(this, request) as CreatePublicKeyCredentialResponse
                    answer.putString("json", made.registrationResponseJson)
                }
                "create-password" -> {
                    val request = CreatePasswordRequest(intent.getStringExtra("user")!!, intent.getStringExtra("password")!!, origin)
                    manager.createCredential(this, request)
                    answer.putString("json", "saved")
                }
                "get" -> {
                    val options = buildList {
                        if (json != null) add(GetPublicKeyCredentialOption(json, hash))
                        if (intent.getBooleanExtra("password", false)) add(GetPasswordOption())
                    }
                    when (val found = manager.getCredential(this, GetCredentialRequest(options, origin)).credential) {
                        is PublicKeyCredential -> answer.putString("json", found.authenticationResponseJson)
                        is PasswordCredential -> {
                            answer.putString("user", found.id)
                            answer.putString("password", found.password)
                        }
                    }
                }
            }
        } catch (e: CreateCredentialException) {
            answer.putString("error", e.type)
        } catch (e: GetCredentialException) {
            answer.putString("error", e.type)
        }
        @Suppress("DEPRECATION")
        val reply = intent.getParcelableExtra<Messenger>("reply")
        reply?.send(Message.obtain().apply { data = answer })
        finish()
    }
}
