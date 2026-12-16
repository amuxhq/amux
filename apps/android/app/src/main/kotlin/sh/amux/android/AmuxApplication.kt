package sh.amux.android

import android.app.Application
import android.os.Build

/**
 * Process-wide application owning the single [PhoneHost] instance.
 */
class AmuxApplication : Application() {
    private var _phone: PhoneHost? = null

    /** The process's phone core host, started on first real launch or replaced by tests. */
    val phone: PhoneHost
        get() = _phone ?: createDefaultPhone().also { _phone = it }

    internal val phoneOrNull: PhoneHost?
        get() = _phone

    internal fun replacePhone(host: PhoneHost) {
        _phone?.close()
        _phone = host
    }

    override fun onCreate() {
        super.onCreate()
        // Avoid spawning live NsdManager / ConnectivityManager / JNI runtime
        // threads during pure Robolectric JVM UI and storybook tests.
        if (!isRobolectric()) {
            phone
        }
    }

    private fun createDefaultPhone(): PhoneHost {
        val host = PhoneHost(
            context = this,
            version = BuildConfig.VERSION_NAME,
            deviceName = PhoneHost.defaultDeviceName(),
            cloud = PhoneHost.CLOUD_PRODUCTION,
            discovers = !isRobolectric(),
        )
        if (!isRobolectric()) {
            host.start()
        }
        return host
    }

    private fun isRobolectric(): Boolean =
        Build.FINGERPRINT.equals("robolectric", ignoreCase = true)
}
