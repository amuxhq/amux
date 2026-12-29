package sh.amux.android

import android.app.Activity
import android.app.KeyguardManager
import android.content.Context
import android.content.pm.PackageManager
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import java.util.concurrent.CompletableFuture
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec
import sh.amux.bridge.LockShown
import sh.amux.bridge.LockWent
import sh.amux.bridge.SecretLock

/**
 * Locks what opens the person's secrets with keys of the Android Keystore,
 * each of which is used once for each fingerprint, face or screen lock the
 * person shows, locking included.
 *
 * What it locked begins with the name of the key that did. A key locks one
 * thing only, so the system asks once for each thing opened.
 */
class AndroidSecretLock(
    private val context: Context,
    /** What the person has in front of them, for the system to ask over. */
    private val screen: () -> Activity?,
) : SecretLock {
    private val keys: KeyStore by lazy { KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) } }

    override fun opens(locked: ByteArray): Boolean = try {
        opening(locked) != null
    } catch (_: GeneralSecurityException) {
        // What can't be looked at just now is not gone.
        true
    }

    override fun shown(): LockShown {
        val asks = context.getSystemService(BiometricManager::class.java)
        if (asks.canAuthenticate(Authenticators.BIOMETRIC_STRONG) != BiometricManager.BIOMETRIC_SUCCESS) {
            return LockShown.SCREEN_LOCK
        }
        // Which of them is set up, no phone says: only which it has.
        val finger = context.packageManager.hasSystemFeature(PackageManager.FEATURE_FINGERPRINT)
        val face = context.packageManager.hasSystemFeature(PackageManager.FEATURE_FACE)
        return when {
            finger && face -> LockShown.FINGERPRINT_OR_FACE
            face -> LockShown.FACE
            else -> LockShown.FINGERPRINT
        }
    }

    override fun lock(plain: ByteArray): LockWent {
        if (!context.getSystemService(KeyguardManager::class.java).isDeviceSecure) {
            return LockWent.Failed("Your secrets are locked with this phone’s screen lock, and it has none. Set one first.")
        }
        val name = ByteArray(NAME_SIZE).also(SecureRandom()::nextBytes)
        val went = attempt {
            val cipher = Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.ENCRYPT_MODE, made(name)) }
            ask("Keep your secrets on this phone", cipher) { listOf(name + it.iv + it.doFinal(plain)) }
        }
        plain.fill(0)
        if (went !is LockWent.Done) runCatching { keys.deleteEntry(alias(name)) }
        return went
    }

    override fun unlock(locked: List<ByteArray>, why: String): LockWent {
        val title = why.replaceFirstChar { it.uppercase() }
        val opened = mutableListOf<ByteArray>()
        for (one in locked) {
            val went = attempt {
                val cipher = opening(one) ?: return@attempt LockWent.Failed(NO_KEY)
                val lock = one.copyOfRange(NAME_SIZE + IV_SIZE, one.size)
                ask(title, cipher) { listOf(it.doFinal(lock)) }
            }
            if (went !is LockWent.Done) {
                opened.forEach { it.fill(0) }
                return went
            }
            opened += went.v1
        }
        return LockWent.Done(opened)
    }

    /** Ready to open [locked] once the person was asked; null where its key is gone. */
    private fun opening(locked: ByteArray): Cipher? {
        if (locked.size <= NAME_SIZE + IV_SIZE) return null
        val key = keys.getKey(alias(locked.copyOf(NAME_SIZE)), null) as? SecretKey ?: return null
        val iv = GCMParameterSpec(TAG_BITS, locked, NAME_SIZE, IV_SIZE)
        return try {
            Cipher.getInstance(TRANSFORMATION).apply { init(Cipher.DECRYPT_MODE, key, iv) }
        } catch (_: KeyPermanentlyInvalidatedException) {
            // The screen lock was taken off, and its keys went with it.
            null
        }
    }

    private fun made(name: ByteArray): SecretKey {
        val spec = KeyGenParameterSpec.Builder(alias(name), KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setUserAuthenticationRequired(true)
            .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG or KeyProperties.AUTH_DEVICE_CREDENTIAL)
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE).apply { init(spec) }.generateKey()
    }

    /** Asks the person, waits for them, and does what [then] says with the cipher they allowed. */
    private fun ask(title: String, cipher: Cipher, then: (Cipher) -> List<ByteArray>): LockWent {
        val answer = CompletableFuture<LockWent>()
        context.mainExecutor.execute {
            val over = screen()
            if (over == null) {
                answer.complete(LockWent.SaidNo)
                return@execute
            }
            val told = object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) {
                    answer.complete(attempt { LockWent.Done(then(cipher)) })
                }

                override fun onAuthenticationError(code: Int, said: CharSequence) {
                    answer.complete(if (code in SAID_NO) LockWent.SaidNo else LockWent.Failed(said.toString()))
                }
            }
            try {
                BiometricPrompt.Builder(over)
                    .setTitle(title)
                    .setAllowedAuthenticators(Authenticators.BIOMETRIC_STRONG or Authenticators.DEVICE_CREDENTIAL)
                    .build()
                    .authenticate(BiometricPrompt.CryptoObject(cipher), CancellationSignal(), context.mainExecutor, told)
            } catch (e: Exception) {
                answer.complete(failed(e))
            }
        }
        return answer.get()
    }

    private inline fun attempt(does: () -> LockWent): LockWent = try {
        does()
    } catch (e: Exception) {
        failed(e)
    }

    private fun failed(why: Exception) = LockWent.Failed(why.message ?: NO_KEY)

    private companion object {
        const val ANDROID_KEYSTORE = "AndroidKeyStore"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val NAME_SIZE = 16
        const val IV_SIZE = 12
        const val TAG_BITS = 128
        const val NO_KEY = "The key that locks your secrets can’t be used on this phone."

        /** The person's no, or the prompt put away with nothing decided. */
        val SAID_NO = setOf(BiometricPrompt.BIOMETRIC_ERROR_USER_CANCELED, BiometricPrompt.BIOMETRIC_ERROR_CANCELED)

        @OptIn(ExperimentalStdlibApi::class)
        fun alias(name: ByteArray): String = "sh.amux.secrets.${name.toHexString()}"
    }
}
