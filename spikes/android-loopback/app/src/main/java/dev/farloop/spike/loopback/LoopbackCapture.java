package dev.farloop.spike.loopback;

import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

/**
 * Listens on the phone's own loopback for the browser's final redirect.
 *
 * The CLI's redirect URI points at http://localhost:PORT/... On the phone nothing listens
 * there, so the app does, for as long as the sign-in tab is open, and records the one
 * request that matches the expected path.
 */
final class LoopbackCapture {
    static final class Hit {
        final String family, method, target, host;

        Hit(String family, String method, String target, String host) {
            this.family = family;
            this.method = method;
            this.target = target;
            this.host = host;
        }
    }

    interface Events {
        void event(String text);

        void hit(Hit hit);
    }

    private final int port;
    private final String expectedPath;
    private final String redirectTo;
    private final String only;
    private final Events events;
    private final List<ServerSocket> servers = new ArrayList<>();
    private volatile boolean stopped;

    /**
     * @param redirectTo when set, the matching request is answered with a 302 to this URL
     *                   (a custom scheme); otherwise with a page that links to it.
     * @param only       "IPv4" or "IPv6" to bind one family only; null binds both.
     */
    LoopbackCapture(int port, String expectedPath, String redirectTo, String only, Events events) {
        this.port = port;
        this.expectedPath = expectedPath;
        this.redirectTo = redirectTo;
        this.only = only;
        this.events = events;
    }

    void start() {
        String[][] families = {{"IPv4 127.0.0.1", "127.0.0.1"}, {"IPv6 ::1", "::1"}};
        for (String[] family : families) {
            if (only != null && !family[0].startsWith(only)) continue;
            try {
                // Binding the loopback address itself is what keeps other devices out.
                ServerSocket server = new ServerSocket();
                server.setReuseAddress(true);
                server.bind(new InetSocketAddress(InetAddress.getByName(family[1]), port), 8);
                servers.add(server);
                events.event("listener ready on " + family[0] + " port " + port);
                new Thread(() -> accept(server, family[0]), "loopback-" + family[1]).start();
            } catch (IOException | SecurityException error) {
                events.event("could NOT listen on " + family[0] + ": " + error);
            }
        }
    }

    void stop() {
        stopped = true;
        for (ServerSocket server : servers) {
            try {
                server.close();
            } catch (IOException ignored) {
            }
        }
        servers.clear();
    }

    private void accept(ServerSocket server, String family) {
        while (!stopped) {
            try {
                Socket socket = server.accept();
                events.event("connection accepted on " + family);
                new Thread(() -> serve(socket, family), "loopback-connection").start();
            } catch (IOException error) {
                if (!stopped) events.event("accept failed on " + family + ": " + error);
                return;
            }
        }
    }

    private void serve(Socket socket, String family) {
        try (Socket connection = socket) {
            connection.setSoTimeout(10_000);
            InputStream in = connection.getInputStream();
            ByteArrayOutputStream buffer = new ByteArrayOutputStream();
            String head = null;
            byte[] chunk = new byte[4096];
            while (head == null && buffer.size() < 64 * 1024) {
                int count = in.read(chunk);
                if (count < 0) break;
                buffer.write(chunk, 0, count);
                byte[] bytes = buffer.toByteArray();
                if (bytes[0] == 0x16) {
                    // A TLS ClientHello: the browser tried to upgrade the navigation to HTTPS.
                    events.event("TLS handshake on " + family + ": the browser tried HTTPS first; dropped");
                    return;
                }
                String text = new String(bytes, StandardCharsets.ISO_8859_1);
                int end = text.indexOf("\r\n\r\n");
                if (end >= 0) head = text.substring(0, end);
            }
            if (head == null) {
                events.event("connection on " + family + " ended after " + buffer.size() + " bytes without a full request");
                return;
            }
            connection.getOutputStream().write(respond(head, family).getBytes(StandardCharsets.UTF_8));
            connection.getOutputStream().flush();
        } catch (IOException error) {
            events.event("connection failed on " + family + ": " + error);
        }
    }

    private String respond(String head, String family) {
        String[] lines = head.split("\r\n");
        String[] parts = lines[0].split(" ");
        if (parts.length != 3) return "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        String method = parts[0];
        String target = parts[1];
        int query = target.indexOf('?');
        String path = query < 0 ? target : target.substring(0, query);
        String host = null;
        for (String line : lines) {
            if (line.toLowerCase().startsWith("host:")) host = line.substring(5).trim();
        }

        if (!path.equals(expectedPath)) {
            events.event("unrelated request on " + family + ": " + method + " " + path);
            return "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        }
        events.hit(new Hit(family, method, target, host));
        if (redirectTo != null) {
            return "HTTP/1.1 302 Found\r\nLocation: " + redirectTo
                    + "\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        }
        String body = "<!doctype html><meta name=viewport content='width=device-width'>"
                + "<body style='font:17px sans-serif;padding:2em'>Captured. Returning to the app…";
        return "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nContent-Length: "
                + body.getBytes(StandardCharsets.UTF_8).length + "\r\nConnection: close\r\n\r\n" + body;
    }
}
