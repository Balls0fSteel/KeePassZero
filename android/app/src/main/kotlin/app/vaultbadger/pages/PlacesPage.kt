package app.vaultbadger.pages

import android.content.ActivityNotFoundException
import android.content.Context
import android.net.Uri
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import app.vaultbadger.AppModel
import app.vaultbadger.FileWindow
import app.vaultbadger.Page
import app.vaultbadger.R
import app.vaultbadger.core.Cloud
import app.vaultbadger.core.CloudAccount
import app.vaultbadger.core.CloudItem
import app.vaultbadger.core.Failure
import app.vaultbadger.core.SignInState
import app.vaultbadger.core.StorageException
import app.vaultbadger.ui.Hint
import app.vaultbadger.ui.IconAction
import app.vaultbadger.ui.Line
import app.vaultbadger.ui.MenuLine
import app.vaultbadger.ui.NothingHere
import app.vaultbadger.ui.Onward
import app.vaultbadger.ui.PageFrame
import app.vaultbadger.ui.Panel
import app.vaultbadger.ui.PanelRow
import app.vaultbadger.ui.Section
import app.vaultbadger.ui.Warning
import app.vaultbadger.ui.Words
import app.vaultbadger.ui.ago
import app.vaultbadger.ui.panel
import app.vaultbadger.ui.rememberNewFile
import app.vaultbadger.ui.rememberOpenFile
import app.vaultbadger.ui.words
import java.io.File
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch

/** Opens the service's page in the browser. The answer comes to [Cloud.signIn]. */
fun AppModel.signIn(context: Context, cloud: Cloud, picking: Boolean = false, account: CloudAccount? = null) {
    core.sessions.expectReturn()
    try {
        context.startActivity(cloud.startSignIn(picking, account))
    } catch (_: ActivityNotFoundException) {
        cloud.signInSeen()
        problem = Words(R.string.no_browser)
    }
}

/**
 * Where a database is, or where a new one goes. [newName] is the file to create; null opens one.
 * [onFile] gets its address.
 */
class PlacesPage(app: AppModel, private val newName: String? = null, private val onFile: (Uri) -> Unit) : Page(app) {
    @Composable
    override fun Content() {
        val context = LocalContext.current
        val open = rememberOpenFile(app, FileWindow.Kind.OPEN, onFile)
        val create = rememberNewFile(app, onFile)
        PageFrame(stringResource(if (newName == null) R.string.places_open else R.string.places_new), app::back) { inner ->
            LazyColumn(Modifier.fillMaxSize(), contentPadding = inner) {
                item {
                    Panel(modifier = Modifier.padding(top = 8.dp, bottom = 16.dp)) {
                        row {
                            Line(
                                stringResource(R.string.place_phone),
                                Modifier.clickable { if (newName == null) open() else create(newName) },
                                stringResource(R.string.place_phone_hint), R.drawable.ic_phone, trailing = { Onward() },
                            )
                        }
                    }
                }
                app.core.clouds.forEach { cloud -> item(cloud.id) { Service(context, cloud) } }
                item { Hint(stringResource(R.string.sign_in_hint)) }
            }
        }
    }

    @Composable
    private fun Service(context: Context, cloud: Cloud) {
        val accounts by cloud.accounts.collectAsStateWithLifecycle()
        val state by cloud.signIn.collectAsStateWithLifecycle()
        LaunchedEffect(state) {
            val now = state
            if (now is SignInState.Done) {
                cloud.signInSeen()
                val picked = now.picked
                if (picked != null && newName == null) onFile(picked)
                else app.push(CloudPage(app, cloud, now.account, null, newName, onFile))
            }
        }
        Panel(modifier = Modifier.padding(bottom = 8.dp)) {
            accounts.forEach { account ->
                row {
                    Line(
                        cloud.name, Modifier.clickable { app.push(CloudPage(app, cloud, account, null, newName, onFile)) },
                        account.label, R.drawable.ic_cloud, trailing = { AccountMenu(cloud, account) },
                    )
                }
            }
            row {
                Line(
                    stringResource(R.string.sign_in_to, cloud.name), Modifier.clickable { app.signIn(context, cloud, cloud.picks && newName == null) },
                    icon = if (accounts.isEmpty()) R.drawable.ic_cloud else R.drawable.ic_add,
                )
            }
        }
        when (val now = state) {
            SignInState.Running -> Hint(stringResource(R.string.signing_in))
            is SignInState.Failed -> now.reason?.let { Warning(it.words().text()) }
            else -> Unit
        }
    }

    @Composable
    private fun AccountMenu(cloud: Cloud, account: CloudAccount) = Box {
        var open by remember { mutableStateOf(false) }
        IconAction(R.drawable.ic_more, stringResource(R.string.more_for, account.label)) { open = true }
        DropdownMenu(open, { open = false }) {
            MenuLine(stringResource(R.string.sign_out), R.drawable.ic_close) {
                open = false
                app.viewModelScope.launch { cloud.signOut(account) }
            }
        }
    }
}

/** One folder of a cloud account; its top also shows every database the service's search finds. */
class CloudPage(
    app: AppModel, private val cloud: Cloud, private val account: CloudAccount, private val folder: CloudItem?,
    private val newName: String?, private val onFile: (Uri) -> Unit,
) : Page(app) {
    private var found by mutableStateOf<List<CloudItem>>(emptyList())
    private var items by mutableStateOf<List<CloudItem>?>(null)
    private var problem by mutableStateOf<Failure?>(null)
    private var working by mutableStateOf(false)

    init {
        load()
    }

    private fun load() {
        if (working) return
        working = true
        problem = null
        scope.launch {
            try {
                coroutineScope {
                    // The search is a help only: its failure must not hide the folders.
                    if (folder == null && newName == null && !cloud.picks) launch {
                        found = try {
                            cloud.databases(account)
                        } catch (_: StorageException) {
                            emptyList()
                        }
                    }
                    items = async { cloud.list(account, folder?.id) }.await()
                }
            } catch (e: StorageException) {
                problem = e.reason
            }
            working = false
        }
    }

    private fun create(name: String) {
        if (working) return
        working = true
        problem = null
        scope.launch {
            try {
                onFile(cloud.create(account, folder?.id, name))
            } catch (e: StorageException) {
                problem = e.reason
            }
            working = false
        }
    }

    @Composable
    override fun Content() {
        val context = LocalContext.current
        val state by cloud.signIn.collectAsStateWithLifecycle()
        LaunchedEffect(state) {
            val now = state
            if (now is SignInState.Done) {
                val picked = now.picked
                if (picked != null && newName == null) {
                    cloud.signInSeen()
                    onFile(picked)
                } else if (problem == Failure.SIGN_IN || cloud.picks) {
                    cloud.signInSeen()
                    load()
                }
            }
        }
        PageFrame(
            folder?.name ?: cloud.name, app::back,
            actions = { IconAction(R.drawable.ic_refresh, stringResource(R.string.refresh), enabled = !working) { load() } },
            bottom = {
                if (newName != null) Button(
                    { create(newName) },
                    Modifier.fillMaxWidth().navigationBarsPadding().padding(16.dp).heightIn(min = 52.dp),
                    enabled = !working && items != null,
                ) { Text(stringResource(R.string.cloud_here)) }
            },
        ) { inner ->
            val folders = items.orEmpty().filter { it.isFolder }
            val files = items.orEmpty().filter { !it.isFolder && it.name.endsWith(".kdbx", ignoreCase = true) }
            LazyColumn(Modifier.fillMaxSize(), contentPadding = inner) {
                problem?.let { reason ->
                    item {
                        Warning(
                            if (reason == Failure.CONFLICT) stringResource(R.string.cloud_name_taken) else reason.words().text(),
                        )
                        Row(Modifier.padding(horizontal = 8.dp)) {
                            if (reason == Failure.SIGN_IN) {
                                TextButton({ app.signIn(context, cloud) }) { Text(stringResource(R.string.sign_in)) }
                            } else if (reason != Failure.CONFLICT) {
                                TextButton(::load) { Text(stringResource(R.string.try_again)) }
                            }
                        }
                    }
                }
                if (working) item {
                    Box(Modifier.fillMaxWidth().padding(24.dp), Alignment.Center) { CircularProgressIndicator(Modifier.size(28.dp)) }
                }
                if (cloud.picks && newName == null) item {
                    PanelRow(isFirst = true, isLast = true) {
                        Line(
                            stringResource(R.string.cloud_pick, cloud.name),
                            Modifier.clickable { app.signIn(context, cloud, true, account) },
                            stringResource(R.string.cloud_pick_hint), R.drawable.ic_add,
                        )
                    }
                    (state as? SignInState.Failed)?.reason?.let { Warning(it.words().text()) }
                }
                if (found.isNotEmpty()) {
                    item { Section(stringResource(R.string.cloud_databases)) }
                    panel(found, { "found-" + it.id }) { File(it, it.place) }
                }
                val new = files.filter { file -> found.none { it.id == file.id } }
                if (new.isNotEmpty()) {
                    item { Section(stringResource(if (cloud.picks) R.string.cloud_picked else R.string.cloud_files)) }
                    panel(new, { it.id }) { File(it, null) }
                }
                if (folders.isNotEmpty()) {
                    item { Section(stringResource(R.string.cloud_folders)) }
                    panel(folders, { it.id }) {
                        Line(
                            it.name,
                            Modifier.clickable { app.push(CloudPage(app, cloud, account, it, newName, onFile)) },
                            icon = R.drawable.ic_folder, trailing = { Onward() },
                        )
                    }
                }
                if (items != null && folders.isEmpty() && files.isEmpty() && found.isEmpty() && !cloud.picks) {
                    item { NothingHere(R.drawable.ic_folder, stringResource(R.string.cloud_empty)) }
                }
            }
        }
    }

    /** For a new database the files only show which names are taken. */
    @Composable
    private fun File(file: CloudItem, place: String?) = Line(
        file.name,
        if (newName == null) Modifier.clickable { onFile(cloud.address(account, file)) } else Modifier,
        listOfNotNull(place, file.changed?.let { ago(it) }).joinToString(" · "), R.drawable.ic_database,
    )
}
