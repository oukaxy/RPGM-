package id.rpgtl.app.ui.common

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.layout.heightIn
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import id.rpgtl.app.ui.theme.ControlShape
import kotlinx.coroutines.delay

/**
 * Pure 5-second two-tap confirmation state machine for destructive or mass actions.
 */
class TwoTapConfirmController(
    private val windowMs: Long = 5_000L,
    private val clockMs: () -> Long = { System.currentTimeMillis() },
) {
    var armedKey: String? = null
        private set
    private var armedAtMs: Long = 0L

    fun isArmed(key: String, nowMs: Long = clockMs()): Boolean {
        if (armedKey != key) return false
        if ((nowMs - armedAtMs) >= windowMs) {
            armedKey = null
            return false
        }
        return true
    }

    /**
     * Returns true if the action should execute now; false if it just armed the button.
     */
    fun tap(key: String, nowMs: Long = clockMs()): Boolean {
        return if (isArmed(key, nowMs)) {
            armedKey = null
            true
        } else {
            armedKey = key
            armedAtMs = nowMs
            false
        }
    }

    fun disarm() {
        armedKey = null
    }
}

@Composable
fun TwoTapConfirmButton(
    label: String,
    confirmLabel: String,
    onConfirm: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    outlined: Boolean = false,
    destructive: Boolean = false,
    confirmKey: String = label,
) {
    val controller = remember { TwoTapConfirmController() }
    var armed by remember(confirmKey) { mutableStateOf(false) }
    var armTick by remember(confirmKey) { mutableLongStateOf(0L) }

    LaunchedEffect(confirmKey, armTick) {
        if (armed) {
            delay(5_000L)
            controller.disarm()
            armed = false
        }
    }

    val handleClick: () -> Unit = {
        if (controller.tap(confirmKey)) {
            armed = false
            onConfirm()
        } else {
            armed = true
            armTick++
        }
    }

    val activeText = if (armed) confirmLabel else label
    if (outlined && !armed) {
        OutlinedButton(
            onClick = handleClick,
            enabled = enabled,
            shape = ControlShape,
            contentPadding = CompactButtonPadding,
            modifier = modifier.heightIn(min = 44.dp),
            border = if (destructive) {
                BorderStroke(1.dp, MaterialTheme.colorScheme.error.copy(alpha = 0.7f))
            } else {
                ButtonDefaults.outlinedButtonBorder(enabled)
            },
            colors = if (destructive) {
                ButtonDefaults.outlinedButtonColors(contentColor = MaterialTheme.colorScheme.error)
            } else {
                ButtonDefaults.outlinedButtonColors()
            },
        ) {
            Text(
                text = activeText,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Ellipsis,
            )
        }
    } else {
        val colors = when {
            armed && destructive -> ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.error,
                contentColor = MaterialTheme.colorScheme.onError,
            )
            armed -> ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.tertiary,
                contentColor = MaterialTheme.colorScheme.onTertiary,
            )
            destructive -> ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.errorContainer,
                contentColor = MaterialTheme.colorScheme.onErrorContainer,
            )
            else -> ButtonDefaults.buttonColors()
        }
        Button(
            onClick = handleClick,
            enabled = enabled,
            shape = ControlShape,
            contentPadding = CompactButtonPadding,
            modifier = modifier.heightIn(min = 44.dp),
            colors = colors,
        ) {
            Text(
                text = activeText,
                maxLines = 1,
                softWrap = false,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}
