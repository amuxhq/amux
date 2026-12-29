# Keep stack-trace line numbers so R8 mapping.txt can de-obfuscate release reports.
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile

# JNA native library loading, direct mapping, structures, and callbacks used by UniFFI.
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class * extends com.sun.jna.Structure {
    public *;
    protected *;
}
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
    public <init>(...);
}
-dontwarn com.sun.jna.**
-dontwarn java.awt.**

# UniFFI JNA direct-mapped native entry points and structs.
-keep class sh.amux.**.UniffiLib { *; }
-keep class sh.amux.**.IntegrityCheckingUniffiLib { *; }
-keep class sh.amux.bridge.PhoneApp { *; }
-keep class sh.amux.**$ByValue { *; }
-keep class sh.amux.**$ByReference { *; }

# What crates/gui-android calls, by name.
-keep class sh.amux.drawn.PageView { boolean canPaste(); void copy(java.lang.String); void follow(); void opens(sh.amux.drawn.PageMenu); java.lang.String pasted(); android.view.View hosted(long); }
-keep class sh.amux.drawn.PageMenu { *; }
-keep class sh.amux.drawn.Stills { *; }
