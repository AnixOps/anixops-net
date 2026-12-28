package io.anixops.net.platform

import java.util.concurrent.Callable
import java.util.concurrent.Executors
import java.util.concurrent.Future
import java.util.concurrent.TimeUnit
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

/** A computer's action is allowed by the user's tap alone, and a question never outlives its time. */
class ComputerConfirmationsTest {
    private val confirmations = ComputerConfirmations()
    private val threads = Executors.newCachedThreadPool()
    private val connect = ComputerAction("connect")

    @After
    fun stop() {
        threads.shutdownNow()
    }

    private fun ask(name: String, timeoutMillis: Long = LONG): Future<ComputerConfirmation> =
        threads.submit(Callable { confirmations.ask("id-$name", name, connect, timeoutMillis) })

    /** The question of [name] once it is the one shown. */
    private fun shown(name: String): ComputerRequest {
        val until = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
        while (System.nanoTime() < until) {
            confirmations.current.value?.let { if (it.computerName == name) return it }
            Thread.sleep(5)
        }
        throw AssertionError("$name was never shown")
    }

    private fun Future<ComputerConfirmation>.result() = get(5, TimeUnit.SECONDS)

    @Test
    fun nothingIsAskedWhileTheAppIsNotInFront() {
        val refused = assertThrows(IllegalStateException::class.java) { confirmations.ask("id", "laptop", connect, LONG) }
        assertEquals(ComputerConfirmations.NOT_IN_FRONT, refused.message)
        confirmations.enterForeground()
        confirmations.leaveForeground()
        assertThrows(IllegalStateException::class.java) { confirmations.ask("id", "laptop", connect, LONG) }
        assertNull(confirmations.current.value)
    }

    @Test
    fun theUsersTapIsTheAnswer() {
        confirmations.enterForeground()
        val allowed = ask("laptop")
        confirmations.answer(shown("laptop").id, allow = true, forKind = true)
        assertEquals(ComputerConfirmation(ComputerAnswer.Allowed, forKind = true), allowed.result())
        val denied = ask("laptop")
        // A refusal grants nothing, whatever the switch in the dialog said.
        confirmations.answer(shown("laptop").id, allow = false, forKind = true)
        assertEquals(ComputerConfirmation(ComputerAnswer.Denied), denied.result())
        assertNull(confirmations.current.value)
    }

    @Test
    fun aQuestionNobodyAnswersEndsAsNoAnswer() {
        confirmations.enterForeground()
        assertEquals(ComputerConfirmation(ComputerAnswer.NoAnswer), ask("laptop", timeoutMillis = 20).result())
        assertNull(confirmations.current.value)
    }

    @Test
    fun questionsAreShownOneAtATimeAndATapAnswersOnlyTheShownOne() {
        confirmations.enterForeground()
        val first = ask("first")
        val firstId = shown("first").id
        val second = ask("second")
        // Not the one shown: ignored.
        confirmations.answer(firstId + 1, allow = true)
        confirmations.answer(firstId, allow = false)
        assertEquals(ComputerAnswer.Denied, first.result().answer)
        val next = shown("second")
        // A late tap on the first question does not answer the second.
        confirmations.answer(firstId, allow = true)
        assertEquals("second", confirmations.current.value?.computerName)
        confirmations.answer(next.id, allow = true)
        assertEquals(ComputerAnswer.Allowed, second.result().answer)
    }

    @Test
    fun aQueuedQuestionKeepsItsOwnTime() {
        confirmations.enterForeground()
        val first = ask("first")
        val firstId = shown("first").id
        // Never shown, and over while the first still waits.
        assertEquals(ComputerAnswer.NoAnswer, ask("second", timeoutMillis = 20).result().answer)
        assertEquals(firstId, confirmations.current.value?.id)
        confirmations.answer(firstId, allow = true)
        assertEquals(ComputerAnswer.Allowed, first.result().answer)
        assertNull(confirmations.current.value)
    }

    private companion object {
        const val LONG = 10_000L
    }
}
