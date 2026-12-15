package sh.amux.android

import android.app.Application
import android.os.Build
import sh.amux.core.runtime.NoOpNetworkWatcher

/**
 * Process-wide application owning the single [Composition] instance.
 */
class AmuxApplication : Application() {
    lateinit var composition: Composition
        private set

    internal val compositionOrNull: Composition?
        get() = if (::composition.isInitialized) composition else null

    /** The app run on its phone core, in place of [composition], where a debug build's launch asks for it. */
    var phone: PhoneHost? = null
        private set

    internal fun runOnPhone(host: PhoneHost) {
        phone = host
    }

    override fun onCreate() {
        super.onCreate()
        val overrides = DebugHooks.compositionOverrides ?: defaultOverrides()
        composition = Composition(context = this, overrides = overrides)
        DebugHooks.onApplicationCreated(this, composition)
    }

    internal fun replaceCompositionForTest(newComposition: Composition) {
        composition = newComposition
    }

    private fun defaultOverrides(): CompositionOverrides {
        // Avoid spawning live NsdManager / ConnectivityManager / JNI runtime /
        // Firebase threads during pure Robolectric JVM UI and storybook tests.
        val isRobolectric = Build.FINGERPRINT.equals("robolectric", ignoreCase = true)
        return if (isRobolectric) {
            CompositionOverrides(
                useSystemDiscovery = false,
                useSystemPush = false,
                useSystemBilling = false,
                networkWatch = NoOpNetworkWatcher,
                autoStart = false,
                attachProcessLifecycle = false,
            )
        } else {
            CompositionOverrides()
        }
    }

}
