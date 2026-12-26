package app.keepasszero.fill.passkey

import android.content.Intent
import androidx.annotation.RequiresApi
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.material3.Button
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.credentials.CreateCredentialResponse
import androidx.credentials.CreatePasswordRequest
import androidx.credentials.CreatePasswordResponse
import androidx.credentials.CreatePublicKeyCredentialRequest
import androidx.credentials.CreatePublicKeyCredentialResponse
import androidx.credentials.exceptions.CreateCredentialCancellationException
import androidx.credentials.exceptions.CreateCredentialException
import androidx.credentials.exceptions.CreateCredentialUnknownException
import androidx.credentials.exceptions.domerrors.InvalidStateError
import androidx.credentials.exceptions.domerrors.NotSupportedError
import androidx.credentials.exceptions.domerrors.SecurityError
import androidx.credentials.exceptions.publickeycredential.CreatePublicKeyCredentialDomException
import androidx.credentials.provider.PendingIntentHandler
import app.keepasszero.core.Session
import app.keepasszero.ffi.Command
import app.keepasszero.ffi.EntryEdit
import app.keepasszero.ffi.VaultException
import app.keepasszero.fill.Fill
import app.keepasszero.fill.FillTarget
import app.keepasszero.fill.Login
import app.keepasszero.fill.Logins
import app.keepasszero.fill.NewLogin
import app.keepasszero.fill.PageIntents
import app.keepasszero.fill.R
import app.keepasszero.fill.ui.Choice
import app.keepasszero.fill.ui.Fact
import app.keepasszero.fill.ui.FormColumn
import app.keepasszero.fill.ui.GroupChoice
import app.keepasszero.fill.ui.GroupPicker
import app.keepasszero.fill.ui.Message
import app.keepasszero.fill.ui.PageFrame
import app.keepasszero.fill.ui.SaveLoginPage
import app.keepasszero.fill.ui.SaveStatus
import app.keepasszero.fill.ui.Saver
import app.keepasszero.fill.ui.SecureActivity
import app.keepasszero.fill.ui.SessionGate
import app.keepasszero.fill.ui.groupChoices
import kotlinx.coroutines.launch

/**
 * Saves a new passkey or password for a site or app. The site hears of a passkey only when
 * the database file holds it: a site that knows a passkey nobody has locks its user out.
 */
@RequiresApi(34)
internal class SaveCredentialActivity : SecureActivity() {
    private class PasskeyJob(val rpId: String, val options: PasskeyCreation, val suppliedHash: ByteArray?)

    /** What was made in which database, to undo it when the site never hears of it. [joined]: the entry was there before, and only the passkey in it is ours. */
    private class Made(val session: Session, val entryId: String, val joined: Boolean)

    private lateinit var caller: Caller
    private var passkey: PasskeyJob? = null
    private var login: NewLogin? = null
    private var made: Made? = null
    private var answered = false
    private var saver by mutableStateOf<Saver?>(null)

    /** What closing the page tells the site. */
    private var failure: CreateCredentialException = CreateCredentialCancellationException()

    override fun prepare(): Boolean {
        val request = PendingIntentHandler.retrieveProviderCreateCredentialRequest(intent)
            ?: return false.also { fail(CreateCredentialUnknownException()) }
        caller = Caller.of(this, request.callingAppInfo)
            ?: return false.also { fail(CreatePublicKeyCredentialDomException(SecurityError())) }
        when (val wanted = request.callingRequest) {
            is CreatePublicKeyCredentialRequest -> {
                val options = try {
                    PasskeyCreation.parse(wanted.requestJson)
                } catch (_: BadRequest) {
                    return false.also { fail(CreateCredentialUnknownException()) }
                }
                val rpId = RelyingParty.of(options.rpId, caller)
                    ?: return false.also { fail(CreatePublicKeyCredentialDomException(SecurityError())) }
                passkey = PasskeyJob(rpId, options, wanted.clientDataHash)
            }
            is CreatePasswordRequest -> login = NewLogin(
                when (val from = caller) {
                    is Caller.Browser -> FillTarget.Site(from.origin)
                    is Caller.App -> FillTarget.App(from.packageName)
                },
                wanted.id,
                wanted.password.toByteArray(),
            )
            else -> return false.also { fail(CreateCredentialUnknownException()) }
        }
        return true
    }

    override fun close() = fail(failure)

    override fun onDestroy() {
        super.onDestroy()
        login?.wipe()
        // Also when the page went away by itself, and after a save that still runs.
        if (isFinishing && !answered) Fill.scope.launch { made?.let { removeUnused(it) } }
    }

    @Composable
    override fun Page() {
        val job = passkey
        val title = stringResource(if (job != null) R.string.fill_save_passkey else R.string.fill_save_login)
        if (job != null && !job.options.acceptsEs256) {
            failure = CreatePublicKeyCredentialDomException(NotSupportedError())
            PageFrame(title, ::close) {
                Message(stringResource(R.string.fill_cannot_save), stringResource(R.string.fill_unsupported_passkey), it)
            }
            return
        }
        SessionGate(
            services,
            title,
            job?.let { stringResource(R.string.fill_save_passkey_for, it.rpId) },
            intent.getStringExtra(PageIntents.DATABASE),
            ::close,
            canSwitch = saver?.let { !it.busy && !it.changed } ?: true,
        ) { session, modifier ->
            val current = remember(session) { Saver(session).also { saver = it } }
            if (job != null) {
                PasskeyForm(session, job, current, modifier)
            } else {
                SaveLoginPage(session, login!!, current, modifier) { answer(CreatePasswordResponse()) }
            }
        }
    }

    private class Place(val refusal: Int?, val groups: List<GroupChoice>, val logins: List<Login>)

    @Composable
    private fun PasskeyForm(session: Session, job: PasskeyJob, saver: Saver, modifier: Modifier) {
        var place by remember(session) { mutableStateOf<Place?>(null) }
        var group by remember(session) { mutableStateOf<GroupChoice?>(null) }
        var login by remember(session) { mutableStateOf<Login?>(null) }
        LaunchedEffect(session) {
            place = try {
                session.read { vault ->
                    val existing = vault.passkeys(job.rpId)
                    val earlier = made?.entryId
                    // Locked and opened again after a save that failed: go on with that passkey.
                    if (earlier != null && existing.any { it.entryId == earlier }) {
                        made = Made(session, earlier, made?.joined ?: true)
                        saver.resume()
                    }
                    val excluded = existing.any { have -> job.options.excluded.any { it.contentEquals(have.credentialId) } }
                    Place(
                        when {
                            vault.info().needsUpgrade && !session.allowUpgrade -> R.string.fill_old_format
                            excluded -> R.string.fill_excluded_passkey
                            else -> null
                        },
                        groupChoices(vault),
                        Logins.withoutPasskey(vault, job.rpId, job.options.userName),
                    )
                }.also {
                    group = it.groups.firstOrNull()
                    // One account, one entry (D45). Another name is the user's choice.
                    login = it.logins.firstOrNull()
                        ?.takeIf { first ->
                            job.options.userName.isNotEmpty() && first.userName.equals(job.options.userName, ignoreCase = true)
                        }
                    failure = if (it.refusal == R.string.fill_excluded_passkey) {
                        CreatePublicKeyCredentialDomException(InvalidStateError())
                    } else {
                        CreateCredentialCancellationException()
                    }
                }
            } catch (_: VaultException) {
                null
            }
        }
        val known = place ?: return
        if (known.refusal != null) {
            Message(stringResource(R.string.fill_cannot_save), stringResource(known.refusal), modifier)
            return
        }
        FormColumn(modifier) {
            (caller as? Caller.App)?.let {
                Text(stringResource(R.string.fill_confirm_new_passkey, it.label, job.rpId))
                Fact(stringResource(R.string.fill_app), it.label)
                Fact(stringResource(R.string.fill_app_id), it.packageName)
            }
            Fact(stringResource(R.string.fill_site), job.rpId)
            Fact(
                stringResource(R.string.fill_user_name),
                job.options.userName.ifEmpty { stringResource(R.string.fill_no_user_name) },
            )
            Fact(stringResource(R.string.fill_database), session.database.title)
            val editable = !saver.busy && !saver.changed
            if (known.logins.isNotEmpty()) {
                Column(Modifier.selectableGroup()) {
                    known.logins.forEach { entry ->
                        val text = if (entry.userName.isEmpty()) {
                            stringResource(R.string.fill_add_to_entry, entry.title)
                        } else {
                            stringResource(R.string.fill_add_to_entry_of, entry.title, entry.userName)
                        }
                        Choice(text, login == entry, editable) { login = entry }
                    }
                    Choice(stringResource(R.string.fill_new_entry), login == null, editable) { login = null }
                }
            }
            if (login == null) GroupPicker(known.groups, group, editable) { group = it }
            SaveStatus(saver, stringResource(R.string.fill_passkey_not_used))
            Button(
                { create(session, job, saver, login?.id, group?.id) },
                Modifier.fillMaxWidth(),
                enabled = !saver.busy && (login != null || group != null),
            ) { Text(stringResource(if (saver.changed) R.string.fill_try_again else R.string.fill_save_passkey)) }
        }
    }

    private fun create(session: Session, job: PasskeyJob, saver: Saver, loginId: String?, groupId: String?) {
        // Outlives the page, so that a passkey made too late can be taken out again.
        Fill.scope.launch {
            val saved = saver.run {
                edit {
                    listOf(
                        Command.CreatePasskey(
                            groupId.takeIf { loginId == null }, loginId,
                            job.rpId, job.options.userName, job.options.userHandle,
                        ),
                    )
                }.also { outcome ->
                    (loginId ?: outcome.createdId)?.let { made = Made(session, it, joined = loginId != null) }
                }
            }
            if (isFinishing || isDestroyed) {
                made?.let { removeUnused(it) }
            } else if (saved) {
                made?.let { answerPasskey(session, job, it.entryId) }
            }
        }
    }

    private suspend fun answerPasskey(session: Session, job: PasskeyJob, entryId: String) {
        val json = try {
            val data = ClientData.of(ClientData.CREATE, job.options.challenge, caller, job.suppliedHash)
            val made = session.read { it.passkeyRegistration(entryId) }
            Answer.registration(
                made.credentialId, made.authenticatorData, made.attestationObject, data.json, job.options.wantsCredProps,
            )
        } catch (_: VaultException) {
            return fail(CreateCredentialUnknownException())
        } catch (_: BadRequest) {
            return fail(CreateCredentialUnknownException())
        }
        answer(CreatePublicKeyCredentialResponse(json))
    }

    /** The site was told that it failed, so this passkey opens nothing. */
    private suspend fun removeUnused(unused: Made) {
        made = null
        try {
            unused.session.edit {
                listOf(
                    if (unused.joined) {
                        Command.EditEntry(unused.entryId, listOf(EntryEdit.RemovePasskey))
                    } else {
                        Command.DeleteEntry(unused.entryId)
                    },
                )
            }
        } catch (_: VaultException) {
            // Locked meanwhile: the passkey stays until it is removed by hand (D45).
        }
    }

    private fun answer(response: CreateCredentialResponse) {
        if (answered || isFinishing) return
        answered = true
        val result = Intent()
        PendingIntentHandler.setCreateCredentialResponse(result, response)
        setResult(RESULT_OK, result)
        finish()
    }

    private fun fail(reason: CreateCredentialException) {
        if (answered) return
        val result = Intent()
        PendingIntentHandler.setCreateCredentialException(result, reason)
        setResult(RESULT_OK, result)
        finish()
    }
}
