package com.micrelay

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.Closeable
import java.util.Collections
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class SessionTest {
    private class Resource : Closeable {
        @Volatile var closed = false
        override fun close() {
            closed = true
        }
    }

    @Test
    fun cancelClosesTrackedAndLaterResources() {
        val session = Session()
        val before = session.track(Resource())
        session.cancel()
        val after = session.track(Resource())
        var published = false
        session.ifActive { published = true }
        assertTrue(before.closed)
        assertTrue(after.closed)
        assertFalse(published)
    }

    @Test
    fun usingClosesAndForgetsTheResource() {
        val session = Session()
        val resource = Resource()
        session.using(resource) { assertFalse(it.closed) }
        assertTrue(resource.closed)
        resource.closed = false
        session.cancel()
        assertFalse(resource.closed)
    }

    @Test
    fun restartDoesNotBlockAndNewBodyWaitsForTheOld() {
        val runner = SessionRunner("test")
        val order = Collections.synchronizedList(mutableListOf<String>())
        val started = CountDownLatch(1)
        val release = CountDownLatch(1)
        val done = CountDownLatch(1)
        runner.start {
            started.countDown()
            release.await()
            order.add("vieja termina")
        }
        assertTrue(started.await(2, TimeUnit.SECONDS))
        runner.start { // vuelve enseguida aunque la vieja siga trabada
            order.add("nueva empieza")
            done.countDown()
        }
        release.countDown()
        assertTrue(done.await(2, TimeUnit.SECONDS))
        assertEquals(listOf("vieja termina", "nueva empieza"), order.toList())
    }

    @Test
    fun locksAreReleasedAfterGraceWithoutConnection() {
        val policy = LockPolicy(graceMs = 100, startMs = 0)
        assertTrue(policy.shouldHold(false, 99))
        assertFalse(policy.shouldHold(false, 100))
        assertTrue(policy.shouldHold(true, 500))
        assertTrue(policy.shouldHold(false, 599))
        assertFalse(policy.shouldHold(false, 600))
    }
}
