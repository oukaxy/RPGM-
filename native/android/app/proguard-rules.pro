# Keep UniFFI generated bindings and JNA symbols intact if minification is ever enabled.
-keep class com.sun.jna.** { *; }
-keep interface com.sun.jna.** { *; }
-keep class uniffi.rpgtl_core.** { *; }
