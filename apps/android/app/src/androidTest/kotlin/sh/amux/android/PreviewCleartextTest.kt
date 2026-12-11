package sh.amux.android

import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.test.platform.app.InstrumentationRegistry
import java.net.InetAddress
import java.net.ServerSocket
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Runs on the minified release build, whose network security config permits
 * cleartext only to `localhost` and its subdomains: a preview's pages are
 * plain HTTP at `*.localhost` names the preview proxy carries to the device,
 * and nothing else the app loads may be.
 *
 * Chromium resolves every `*.localhost` name to this phone's loopback by
 * itself, so one server here answers both loads; only the name differs.
 */
class PreviewCleartextTest {
    @Test
    fun aPreviewPageLoadsAtALocalhostNameAndNowhereElseInCleartext() {
        val server = ServerSocket(0, 8, InetAddress.getByName("127.0.0.1"))
        val serving = thread(isDaemon = true) {
            while (!server.isClosed) {
                val client = runCatching { server.accept() }.getOrNull() ?: break
                client.use { socket ->
                    val reader = socket.getInputStream().bufferedReader()
                    while (reader.readLine()?.isNotEmpty() == true) Unit
                    val body = "<!doctype html><title>Served in cleartext</title>"
                    socket.getOutputStream().write(
                        ("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n" +
                            "Content-Length: ${body.length}\r\nConnection: close\r\n\r\n$body")
                            .toByteArray(),
                    )
                }
            }
        }
        try {
            val port = server.localPort
            assertEquals("Served in cleartext", load("http://site.localhost:$port/"))
            assertEquals(
                "refused: net::ERR_CLEARTEXT_NOT_PERMITTED",
                load("http://127.0.0.1:$port/"),
            )
        } finally {
            server.close()
            serving.join(5_000)
        }
    }

    /** The page's title once [url] loads, or why it was refused. */
    private fun load(url: String): String {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val loaded = CompletableFuture<String>()
        lateinit var view: WebView
        instrumentation.runOnMainSync {
            view = WebView(instrumentation.targetContext)
            view.webViewClient = object : WebViewClient() {
                override fun onReceivedError(
                    view: WebView,
                    request: WebResourceRequest,
                    error: WebResourceError,
                ) {
                    if (request.isForMainFrame) loaded.complete("refused: ${error.description}")
                }

                override fun onPageFinished(view: WebView, url: String) {
                    loaded.complete(view.title.orEmpty())
                }
            }
            view.loadUrl(url)
        }
        try {
            return loaded.get(30, TimeUnit.SECONDS)
        } finally {
            instrumentation.runOnMainSync { view.destroy() }
        }
    }
}
