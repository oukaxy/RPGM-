# Preserve annotations and generic signatures needed by JNA and UniFFI.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod

# JNA 5.15 reflection and native JNI hooks used by UniFFI 0.28.
-keep class com.sun.jna.Native { *; }
-keep class com.sun.jna.NativeLibrary { *; }
-keep class com.sun.jna.NativeLong { *; }
-keep class com.sun.jna.NativeString { *; }
-keep class com.sun.jna.Pointer { *; }
-keep class com.sun.jna.Memory { *; }
-keep class com.sun.jna.PointerType { *; }
-keep class com.sun.jna.IntegerType { *; }
-keep class com.sun.jna.WString { *; }
-keep class com.sun.jna.StringArray { *; }
-keep class com.sun.jna.JNIEnv { *; }
-keep class com.sun.jna.Klass { *; }
-keep class com.sun.jna.Library { *; }
-keep class com.sun.jna.Function { *; }
-keep class com.sun.jna.TypeMapper { *; }
-keep class com.sun.jna.MethodResultContext { *; }
-keep class com.sun.jna.FromNativeContext { *; }
-keep class com.sun.jna.ToNativeContext { *; }
-keep class com.sun.jna.NativeMapped { *; }
-keep class com.sun.jna.Structure { *; }
-keep class com.sun.jna.Structure$* { *; }
-keep class com.sun.jna.Union { *; }
-keep class com.sun.jna.Callback* { *; }
-keep class com.sun.jna.ptr.** { *; }
-keep class com.sun.jna.internal.** { *; }
-keep class * extends com.sun.jna.Structure { public *; }
-keep class * extends com.sun.jna.Union { public *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class * implements com.sun.jna.Library { *; }
-keep class * implements com.sun.jna.NativeMapped { *; }

# UniFFI 0.28 generated bindings, structs, callbacks, and exception types.
-keep interface uniffi.rpgtl_core.*UniffiLib { *; }
-keep class uniffi.rpgtl_core.*UniffiLib$* { *; }
-keep class uniffi.rpgtl_core.Uniffi* { *; }
-keep class uniffi.rpgtl_core.Rust* { *; }
-keep class uniffi.rpgtl_core.ForeignBytes* { *; }
-keep class uniffi.rpgtl_core.FfiConverter* { *; }
-keep class uniffi.rpgtl_core.RpgtlException* { *; }
-keep interface uniffi.rpgtl_core.ProgressListener { *; }
-keep interface uniffi.rpgtl_core.ImportProgressListener { *; }
-keep interface uniffi.rpgtl_core.TextMeasurer { *; }

-dontwarn com.sun.jna.**
-dontwarn java.awt.**
