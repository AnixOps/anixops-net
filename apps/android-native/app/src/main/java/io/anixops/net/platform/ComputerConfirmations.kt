package io.anixops.net.platform

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** The action a paired computer asked for (`client_mcp::Action`); [kind] is what a 15-minute grant covers. */
data class ComputerAction(
    val kind: String,
    val mode: String? = null,
    val node: String? = null,
    val group: String? = null,
    val enabled: Boolean? = null,
    val connection: Long? = null,
)

/** One question for the user; [id] tells a tap which question it answers. */
data class ComputerRequest(
    val id: Long,
    val computerId: String,
    val computerName: String,
    val action: ComputerAction,
)

/** What the user chose; [wire] is `client_mcp::agent::Answer`. */
enum class ComputerAnswer(val wire: String) {
    Allowed("allowed"),
    Denied("denied"),
    NoAnswer("no_answer"),
}

data class ComputerConfirmation(val answer: ComputerAnswer, val forKind: Boolean = false)

/**
 * The questions paired computers wait on (docs/mcp-mobile.md). [ask] blocks a thread of the phone link; the
 * activity shows [current] and answers it. Questions are shown one at a time in the order they came, and each
 * one's time runs while it waits its turn. Only a tap on 允许 allows: a question that runs out of time is
 * [ComputerAnswer.NoAnswer], and one that cannot be shown is refused.
 *
 * A question is taken only while the app is in front. Android does not let an app in the background open a
 * window, and allowing from a notification would let a tap on a locked phone give a computer control, so the
 * computer is told to have the app opened instead.
 */
class ComputerConfirmations {
    private class Waiting(val request: ComputerRequest) {
        val answered = CountDownLatch(1)
        var confirmation: ComputerConfirmation? = null
    }

    private val lock = Any()
    private val waiting = ArrayDeque<Waiting>()
    private var foreground = 0
    private var next = 0L
    private val _current = MutableStateFlow<ComputerRequest?>(null)

    /** The question to show now, or none. */
    val current: StateFlow<ComputerRequest?> = _current.asStateFlow()

    /** An activity that shows the questions started; [leaveForeground] when it stops. */
    fun enterForeground() = synchronized(lock) { foreground += 1 }

    fun leaveForeground() = synchronized(lock) { foreground = (foreground - 1).coerceAtLeast(0) }

    /**
     * Waits at most [timeoutMillis] for the user. Never on the main thread, which has to show the question.
     * Throws [IllegalStateException] with the sentence the computer is given when the user cannot be asked.
     */
    fun ask(computerId: String, computerName: String, action: ComputerAction, timeoutMillis: Long): ComputerConfirmation {
        val entry = synchronized(lock) {
            check(foreground > 0) { NOT_IN_FRONT }
            check(waiting.size < MAX_WAITING) { TOO_MANY }
            next += 1
            Waiting(ComputerRequest(next, computerId, computerName, action)).also {
                waiting.addLast(it)
                show()
            }
        }
        try {
            entry.answered.await(timeoutMillis, TimeUnit.MILLISECONDS)
        } finally {
            synchronized(lock) {
                waiting.remove(entry)
                show()
            }
        }
        return synchronized(lock) { entry.confirmation } ?: ComputerConfirmation(ComputerAnswer.NoAnswer)
    }

    /** The user's choice for the question [id]; ignored unless that question is the one shown. */
    fun answer(id: Long, allow: Boolean, forKind: Boolean = false) = synchronized(lock) {
        val entry = waiting.firstOrNull()?.takeIf { it.request.id == id } ?: return@synchronized
        entry.confirmation = ComputerConfirmation(
            if (allow) ComputerAnswer.Allowed else ComputerAnswer.Denied,
            forKind = allow && forKind,
        )
        waiting.removeFirst()
        show()
        entry.answered.countDown()
    }

    private fun show() {
        _current.value = waiting.firstOrNull()?.request
    }

    companion object {
        /** More than the computers that can be connected at once (four). */
        const val MAX_WAITING = 8

        // Read by the AI tool on the computer, so in English like the client core's refusals.
        const val NOT_IN_FRONT =
            "AnixOps Net is not open on the phone; the user has to open it there before asking again"
        const val TOO_MANY = "too many actions are waiting on the phone"
    }
}
