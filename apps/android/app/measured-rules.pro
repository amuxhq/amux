# Added to the R8-optimised benchmark APK (`//apps/android/app:measured`) so
# `just bench-android` measures optimised Kotlin/Compose bytecode with the
# driving door (`DoorHost` / `BenchDoor`) intact.
-keep class sh.amux.android.DoorHost { *; }
-keep class sh.amux.android.BenchDoor { *; }
-keep class sh.amux.android.BenchDoor$** { *; }
-dontwarn androidx.compose.ui.test.**
-dontwarn org.junit.**
