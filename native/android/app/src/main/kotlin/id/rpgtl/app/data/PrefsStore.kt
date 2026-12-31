package id.rpgtl.app.data

import android.content.Context

data class BackupReminderState(
    val lastBackupAtMs: Long = 0L,
    val lastBackupDone: Int = 0,
    val snoozedUntilMs: Long = 0L,
)

object BackupReminderPolicy {
    const val DAY_MS = 24L * 60L * 60L * 1000L
    const val THREE_DAYS_MS = 3L * DAY_MS
    const val MIN_DELTA_WITH_AGE = 50
    const val FORCE_DELTA = 1000

    fun shouldRemind(
        state: BackupReminderState,
        doneCount: Int,
        nowMs: Long,
    ): Boolean {
        if (doneCount <= 0) return false
        if (nowMs < state.snoozedUntilMs) return false
        if (state.lastBackupAtMs <= 0L) return true
        val delta = doneCount - state.lastBackupDone
        if (delta >= FORCE_DELTA) return true
        if ((nowMs - state.lastBackupAtMs) >= THREE_DAYS_MS && delta >= MIN_DELTA_WITH_AGE) {
            return true
        }
        return false
    }
}

class PrefsStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    var rememberKey: Boolean
        get() = prefs.getBoolean(KEY_REMEMBER_KEY, false)
        set(value) {
            prefs.edit().putBoolean(KEY_REMEMBER_KEY, value).apply()
        }

    var notifiedPermissionAsked: Boolean
        get() = prefs.getBoolean(KEY_NOTIF_ASKED, false)
        set(value) {
            prefs.edit().putBoolean(KEY_NOTIF_ASKED, value).apply()
        }

    fun getBackupState(projectId: String): BackupReminderState = BackupReminderState(
        lastBackupAtMs = prefs.getLong("bkp_at_$projectId", 0L),
        lastBackupDone = prefs.getInt("bkp_done_$projectId", 0),
        snoozedUntilMs = prefs.getLong("bkp_snooze_$projectId", 0L),
    )

    fun shouldRemindBackup(projectId: String, doneCount: Int, nowMs: Long = System.currentTimeMillis()): Boolean =
        BackupReminderPolicy.shouldRemind(getBackupState(projectId), doneCount, nowMs)

    fun recordBackup(projectId: String, doneCount: Int, nowMs: Long = System.currentTimeMillis()) {
        prefs.edit()
            .putLong("bkp_at_$projectId", nowMs)
            .putInt("bkp_done_$projectId", doneCount)
            .putLong("bkp_snooze_$projectId", 0L)
            .apply()
    }

    fun snoozeBackupReminder(projectId: String, nowMs: Long = System.currentTimeMillis()) {
        prefs.edit()
            .putLong("bkp_snooze_$projectId", nowMs + BackupReminderPolicy.DAY_MS)
            .apply()
    }

    fun clearProjectKeys(projectId: String) {
        prefs.edit()
            .remove("bkp_at_$projectId")
            .remove("bkp_done_$projectId")
            .remove("bkp_snooze_$projectId")
            .apply()
    }

    fun clearAll() {
        prefs.edit().clear().apply()
    }

    companion object {
        private const val PREFS_NAME = "rpgtl_prefs"
        private const val KEY_REMEMBER_KEY = "remember_key"
        private const val KEY_NOTIF_ASKED = "notif_asked"
    }
}
