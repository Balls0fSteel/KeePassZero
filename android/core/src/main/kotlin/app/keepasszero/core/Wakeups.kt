package app.keepasszero.core

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context

/**
 * Runs the lock and the clearing of the clipboard while Android has frozen or ended our
 * process, when our own timers stand still. Android may run a job some time late; the timers
 * and the checks on return are the exact part.
 */
class Wakeups : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        Core.start(applicationContext)
        when (params.jobId) {
            LOCK -> Core.lockIfDue()
            CLIPBOARD -> Core.clearClipboard()
        }
        return false
    }

    override fun onStopJob(params: JobParameters) = false

    internal companion object {
        const val LOCK = 0x4b505a01
        const val CLIPBOARD = 0x4b505a02

        fun schedule(context: Context, id: Int, delay: Long?) {
            if (delay == null) return
            val soon = maxOf(delay, 0)
            val job = JobInfo.Builder(id, ComponentName(context, Wakeups::class.java))
                .setMinimumLatency(soon)
                .setOverrideDeadline(soon + 1000)
                .build()
            runCatching { scheduler(context).schedule(job) }
        }

        fun cancel(context: Context, id: Int) = scheduler(context).cancel(id)

        private fun scheduler(context: Context) = context.getSystemService(JobScheduler::class.java)
    }
}
