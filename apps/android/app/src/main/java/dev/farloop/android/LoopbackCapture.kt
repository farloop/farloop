package dev.farloop.android

import java.io.ByteArrayOutputStream
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Semaphore
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread

/**
 * Listens on the phone's own loopback for the browser's last redirect.
 *
 * The CLI's redirect address is http://localhost:PORT/... On the phone nothing listens
 * there, so the app does, for as long as the sign-in page is open. Both loopback addresses
 * are bound: Chrome tries ::1 first for `localhost`, and a redirect to 127.0.0.1 needs the
 * other. Whether a request is the callback is not decided here: [isCallback] asks the engine.
 *
 * Nothing a request carries is logged or kept.
 */
internal class LoopbackCapture(
    private val port: Int,
    /** Given a request target such as `/callback?code=…`: is this the login's callback? */
    private val isCallback: (target: String) -> Boolean,
    /** Called once, after the callback was answered and the listener stopped. */
    private val onCaptured: (target: String) -> Unit,
) {
    private val servers = CopyOnWriteArrayList<ServerSocket>()
    private val captured = AtomicBoolean(false)
    private val connections = Semaphore(MAX_CONNECTIONS)

    @Volatile
    private var stopped = false

    /**
     * Binds the port on 127.0.0.1 and on ::1. Throws when either cannot be bound: another
     * app holding the port could receive the callback instead, so the sign-in must not start.
     */
    @Throws(IOException::class)
    fun start() {
        try {
            for (address in LOOPBACK) {
                val server = ServerSocket()
                servers += server
                // Lets a second sign-in reuse a fixed port (Codex uses 1455) straight away.
                // It does not let two apps listen on the same port.
                server.reuseAddress = true
                // Binding the loopback address itself is what keeps other devices out.
                server.bind(InetSocketAddress(address, port), 8)
            }
        } catch (error: Exception) {
            stop()
            throw error as? IOException ?: IOException(error)
        }
        for (server in servers) thread(name = "farloop-loopback") { accept(server) }
    }

    fun stop() {
        stopped = true
        for (server in servers) runCatching { server.close() }
        servers.clear()
    }

    private fun accept(server: ServerSocket) {
        while (!stopped) {
            val socket = try {
                server.accept()
            } catch (_: IOException) {
                return
            }
            // A local app could open connections and send nothing. They time out, and
            // past a few at once new ones are dropped.
            if (!connections.tryAcquire()) {
                runCatching { socket.close() }
                continue
            }
            thread(name = "farloop-loopback-connection") {
                try {
                    serve(socket)
                } finally {
                    connections.release()
                }
            }
        }
    }

    private fun serve(socket: Socket) {
        var callback: String? = null
        try {
            socket.use { connection ->
                connection.soTimeout = READ_TIMEOUT_MS
                val target = requestTarget(connection) ?: return
                // The first request the engine recognises is the callback; no second one counts.
                val isTheCallback = !captured.get() && isCallback(target) && captured.compareAndSet(false, true)
                if (isTheCallback) callback = target
                val answer = if (isTheCallback) {
                    // The custom scheme closes an Auth Tab by itself, and brings a plain
                    // Custom Tab back to the app through DoneActivity.
                    "HTTP/1.1 302 Found\r\nLocation: $DONE_URL\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                } else {
                    "HTTP/1.1 404 Not Found\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                }
                connection.getOutputStream().run {
                    write(answer.toByteArray(Charsets.US_ASCII))
                    flush()
                }
            }
        } catch (_: IOException) {
            // The browser went away mid-request. A callback that was read still counts.
        } finally {
            callback?.let {
                stop()
                onCaptured(it)
            }
        }
    }

    /** The target of the request line, or null when what arrived is not an HTTP request. */
    private fun requestTarget(connection: Socket): String? {
        val input = connection.getInputStream()
        val buffer = ByteArrayOutputStream()
        val chunk = ByteArray(4096)
        while (buffer.size() < MAX_HEAD_BYTES) {
            val count = input.read(chunk)
            if (count < 0) return null
            buffer.write(chunk, 0, count)
            val bytes = buffer.toByteArray()
            // A TLS hello: the browser tried HTTPS first. Dropped; it retries over HTTP.
            if (bytes[0].toInt() == 0x16) return null
            val head = String(bytes, Charsets.ISO_8859_1)
            if (!head.contains("\r\n\r\n")) continue
            val parts = head.substringBefore("\r\n").split(' ')
            return if (parts.size == 3) parts[1] else null
        }
        return null
    }

    companion object {
        /** Where the callback's answer sends the browser. Auth Tab is opened with this scheme. */
        const val DONE_SCHEME = "farloop"
        const val DONE_URL = "farloop://done"

        private const val READ_TIMEOUT_MS = 10_000
        private const val MAX_HEAD_BYTES = 64 * 1024
        private const val MAX_CONNECTIONS = 8

        // Built from bytes, so no name lookup is involved.
        private val LOOPBACK = listOf(
            InetAddress.getByAddress(byteArrayOf(127, 0, 0, 1)),
            InetAddress.getByAddress(ByteArray(16).also { it[15] = 1 }),
        )
    }
}
