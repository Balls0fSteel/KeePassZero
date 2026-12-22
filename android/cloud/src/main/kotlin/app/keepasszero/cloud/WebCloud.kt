package app.keepasszero.cloud

import android.content.Intent
import android.net.Uri
import android.os.Bundle
import android.os.CancellationSignal
import android.os.SystemClock
import app.keepasszero.core.ChangedMeanwhile
import app.keepasszero.core.Cloud
import app.keepasszero.core.CloudAccount
import app.keepasszero.core.CloudItem
import app.keepasszero.core.CloudState
import app.keepasszero.core.Failure
import app.keepasszero.core.SignInState
import app.keepasszero.core.StorageException
import java.io.File
import java.io.IOException
import java.util.concurrent.ConcurrentHashMap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext

/** One service: who is signed in, the last versions seen, and the way to [Service] for each account. */
internal class WebCloud(
    override val id: String, override val name: String, folder: File, sealer: Sealer, private val login: SignIn,
    private val clock: () -> Long = SystemClock::elapsedRealtime,
    /** Null for the account: it is only now being found out. */
    private val connect: (AccountStore.Kept?, (Boolean) -> String) -> Service,
) : Cloud {

    private class Access(val token: String, val until: Long)

    private val store = AccountStore(File(folder, "accounts"), sealer)
    private val cache = FileCache(File(folder, "files"))
    @Volatile private var kept = store.load()
    private val access = HashMap<String, Access>()
    private val states = ConcurrentHashMap<Uri, CloudState>()

    private val _accounts = MutableStateFlow(kept.map { it.account })
    override val accounts: StateFlow<List<CloudAccount>> = _accounts.asStateFlow()
    private val _signIn = MutableStateFlow<SignInState>(SignInState.Idle)
    override val signIn: StateFlow<SignInState> = _signIn.asStateFlow()

    // Signing in

    override val picks get() = login.canPick

    override fun startSignIn(picking: Boolean, account: CloudAccount?): Intent {
        _signIn.value = SignInState.Running
        return Intent(Intent.ACTION_VIEW, Uri.parse(login.start(picking, account?.label?.takeIf { picks && '@' in it }))).apply {
            // A browser, also where the service's own app opens its addresses. With this extra
            // most show the page as a small tab over the app.
            selector = Intent(Intent.ACTION_VIEW, Uri.parse("https://")).addCategory(Intent.CATEGORY_BROWSABLE)
            putExtras(Bundle().apply { putBinder("android.support.customtabs.extra.SESSION", null) })
        }
    }

    override fun signInSeen() {
        _signIn.value = SignInState.Idle
    }

    /** What the browser brought back. Anything we did not ask for changes nothing. */
    suspend fun answered(answer: Uri) = io {
        fun part(name: String) = runCatching { answer.getQueryParameter(name) }.getOrNull()
        try {
            val tokens = login.answer(part("state"), part("code"), part("error")) ?: return@io
            val refresh = tokens.refresh ?: throw StorageException(Failure.SIGN_IN)
            val person = connect(null) { tokens.access }.person()
            val account = CloudAccount(person.id, person.label)
            synchronized(this) {
                access[person.id] = Access(tokens.access, clock() + tokens.validMs - EARLY_MS)
                keep(kept.filter { it.account.id != person.id } + AccountStore.Kept(account, refresh, person.root))
            }
            val picked = part("picked_file_ids")?.substringBefore(',')?.ifEmpty { null }
            _signIn.value = SignInState.Done(account, picked?.let { address(account, it) })
        } catch (e: StorageException) {
            _signIn.value = SignInState.Failed(e.reason.takeIf { it != Failure.CANCELLED })
        } catch (_: Exception) {
            _signIn.value = SignInState.Failed(Failure.INTERNAL)
        }
    }

    override suspend fun signOut(account: CloudAccount) = io {
        val (gone, last) = synchronized(this) {
            val gone = kept.firstOrNull { it.account.id == account.id }
            val last = access.remove(account.id)?.takeIf { clock() < it.until }
            keep(kept - setOfNotNull(gone))
            gone to last
        }
        // Forgotten here in any case; without a connection the service learns nothing of it.
        if (gone != null) runCatching {
            connect(gone) { fresh -> if (last != null && !fresh) last.token else login.refresh(gone.refresh).access }.signOut()
        }
        Unit
    }

    private fun keep(new: List<AccountStore.Kept>) {
        kept = new
        store.save(new)
        _accounts.value = new.map { it.account }
    }

    /** One at a time: each use of the lasting token brings a new one. */
    @Synchronized
    private fun token(account: String, fresh: Boolean): String {
        if (!fresh) access[account]?.let { if (clock() < it.until) return it.token }
        val known = kept.firstOrNull { it.account.id == account } ?: throw StorageException(Failure.SIGN_IN)
        val tokens = login.refresh(known.refresh)
        access[account] = Access(tokens.access, clock() + tokens.validMs - EARLY_MS)
        tokens.refresh?.let { new ->
            keep(kept.map { if (it === known) AccountStore.Kept(it.account, new, it.root) else it })
        }
        return tokens.access
    }

    private fun service(account: String): Service {
        val known = kept.firstOrNull { it.account.id == account } ?: throw StorageException(Failure.SIGN_IN)
        return connect(known) { token(account, it) }
    }

    // Files

    override suspend fun list(account: CloudAccount, folder: String?): List<CloudItem> = io {
        service(account.id).list(folder)
            .sortedWith(compareBy<CloudItem> { !it.isFolder }.thenBy(String.CASE_INSENSITIVE_ORDER) { it.name })
    }

    override suspend fun databases(account: CloudAccount): List<CloudItem> = io {
        service(account.id).databases().filter { !it.isFolder && it.name.endsWith(".kdbx", ignoreCase = true) }
            .sortedByDescending { it.changed ?: 0 }
    }

    override suspend fun create(account: CloudAccount, folder: String?, name: String): Uri =
        io { address(account, service(account.id).create(folder, name)) }

    override fun address(account: CloudAccount, item: CloudItem) = address(account, item.id)

    private fun address(account: CloudAccount, file: String): Uri =
        Uri.Builder().scheme(Cloud.SCHEME).authority(id).appendPath(account.id).appendPath(file).build()

    private val Uri.account get() = pathSegments.getOrNull(0) ?: throw StorageException(Failure.FILE_MISSING)
    private val Uri.file get() = pathSegments.getOrNull(1) ?: throw StorageException(Failure.FILE_MISSING)

    override suspend fun about(uri: Uri): CloudItem = io {
        cache.load(uri.toString())?.item(uri.file) ?: service(uri.account).about(uri.file).item
    }

    override suspend fun read(uri: Uri, signal: CancellationSignal?, limit: Int): ByteArray {
        val cutter = Cutter()
        signal?.setOnCancelListener { cutter.cut() }
        return try {
            io { newest(uri, limit, cutter) }
        } catch (e: StorageException) {
            throw if (cutter.isCut) StorageException(Failure.CANCELLED) else e
        } finally {
            signal?.setOnCancelListener(null)
        }
    }

    private fun newest(uri: Uri, limit: Int, cutter: Cutter): ByteArray {
        val seen = cache.load(uri.toString())
        try {
            val service = service(uri.account)
            val now = service.about(uri.file)
            if (seen != null && seen.tag == now.tag && seen.bytes.size.toLong() == now.item.size) {
                if (seen.name != now.item.name) cache.save(uri.toString(), now.seen(seen.bytes))
                states[uri] = CloudState.FRESH
                return seen.bytes
            }
            val (file, bytes) = service.download(uri.file, limit, now, cutter)
            cache.save(uri.toString(), file.seen(bytes))
            states[uri] = CloudState.FRESH
            return bytes
        } catch (e: Exception) {
            val reason = (e as? StorageException)?.reason ?: if (e is IOException) Failure.OFFLINE else throw e
            if (seen == null || cutter.isCut || (reason != Failure.OFFLINE && reason != Failure.SIGN_IN)) {
                throw StorageException(reason)
            }
            states[uri] = if (reason == Failure.SIGN_IN) CloudState.SIGN_IN else CloudState.OFFLINE
            return seen.bytes
        }
    }

    override fun state(uri: Uri) = states[uri] ?: CloudState.FRESH

    override suspend fun replace(uri: Uri, bytes: ByteArray, over: String) = io {
        val seen = cache.load(uri.toString())
        if (seen == null || seen.hash != over) throw ChangedMeanwhile()
        val now = service(uri.account).replace(uri.file, bytes, seen.tag)
        // Without this the next read only fetches it again.
        runCatching { cache.save(uri.toString(), now.seen(bytes)) }
        states[uri] = CloudState.FRESH
    }

    override fun forget(uri: Uri) {
        cache.remove(uri.toString())
        states.remove(uri)
    }

    override fun forgetFiles() = cache.clear()

    /** The network off the main thread, and its failures as reasons. */
    private suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) {
        try {
            block()
        } catch (_: IOException) {
            throw StorageException(Failure.OFFLINE)
        } catch (_: org.json.JSONException) {
            throw StorageException(Failure.INTERNAL)
        }
    }

    private companion object {
        /** A token is not used in its last minute. */
        const val EARLY_MS = 60_000L
    }
}
