package sh.amux.testsupport

import android.content.res.AssetManager
import java.io.File
import java.nio.ByteBuffer
import sh.amux.appphone.FfiConverterTypePhoneChanges
import sh.amux.appphone.PhoneChanges
import sh.amux.bridge.ReadFileInterface
import sh.amux.core.mirror.PhoneMirror
import sh.amux.uiformat.CodeScope
import sh.amux.uiformat.FfiConverterTypeCodeScope
import sh.amux.uiformat.FfiConverterTypeHighlightedCode
import sh.amux.uiformat.FfiConverterTypeMarkdown
import sh.amux.uiformat.FoundInFile
import sh.amux.uiformat.HighlightedCode
import sh.amux.uiformat.Markdown
import sh.amux.wire.ByteKey

/**
 * Screens the phone app's core made as this was built (crates/phone-stories),
 * each standing in a state worth drawing or testing.
 */
object PhoneScreens {
    /** A phone that has just been handed the whole of this screen. */
    fun phone(name: String, assets: AssetManager? = null): PhoneMirror =
        PhoneMirror(hand(reader(name, assets)))

    /**
     * What the screen names but does not carry, as the core held it: the
     * files it shows and its pictures' bytes.
     */
    fun held(name: String, assets: AssetManager? = null): Held {
        val bytes = reader("$name.held", assets)
        val files = buildMap {
            repeat(bytes.int) {
                val key = ByteKey(counted(bytes))
                put(
                    key,
                    HeldFile(
                        text = counted(bytes).decodeToString(),
                        bytes = counted(bytes),
                        code = FfiConverterTypeHighlightedCode.read(bytes),
                        prose = FfiConverterTypeMarkdown.read(bytes),
                        scopes = List(bytes.int) { FfiConverterTypeCodeScope.read(bytes) },
                    ),
                )
            }
        }
        val pictures = buildMap {
            repeat(bytes.int) {
                val key = ByteKey(counted(bytes))
                put(key, counted(bytes))
            }
        }
        return Held(files = files, pictures = pictures)
    }

    /** Everything one long visit handed over, in order, and the whole screen it ended at. */
    fun visit(phone: String = "android"): PhoneVisit = PhoneVisit.of(phone)

    private fun reader(name: String, assets: AssetManager?): ByteBuffer {
        val dir = System.getenv("AMUX_PHONE_SCREENS")
        val raw = if (!dir.isNullOrEmpty()) {
            File(File(dir), name).readBytes()
        } else {
            val mgr = requireNotNull(assets) { "AMUX_PHONE_SCREENS is not set" }
            mgr.open("phone-screens/$name").use { it.readBytes() }
        }
        return ByteBuffer.wrap(raw)
    }

    private fun hand(bytes: ByteBuffer): PhoneChanges = FfiConverterTypePhoneChanges.read(bytes)

    /** As many bytes as the big-endian count before them says. */
    private fun counted(bytes: ByteBuffer): ByteArray {
        val length = bytes.int
        return ByteArray(length).also { bytes.get(it) }
    }
}

/** What a screen names but does not carry, by the keys it names them with. */
data class Held(
    val files: Map<ByteKey, HeldFile> = emptyMap(),
    val pictures: Map<ByteKey, ByteArray> = emptyMap(),
) {
    fun blob(hash: ByteKey): ByteArray? = pictures[hash]

    fun file(key: ByteKey): HeldFile? = files[key]
}

/** A file as the core read it. */
data class HeldFile(
    val text: String,
    val bytes: ByteArray,
    val code: HighlightedCode,
    val prose: Markdown,
    val scopes: List<CodeScope>,
) : ReadFileInterface {
    override fun text(): String = text

    override fun bytes(): ByteArray = bytes

    override fun code(): HighlightedCode = code

    override fun prose(): Markdown = prose

    override fun scopes(): List<CodeScope> = scopes

    override fun find(words: String): FoundInFile = FoundInFile(places = emptyList(), count = 0u)
}
