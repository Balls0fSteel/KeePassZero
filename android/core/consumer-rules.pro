# JNA and the generated bindings find each other by name.
-keep class com.sun.jna.** { *; }
-keep class app.vaultbadger.ffi.** { *; }
-dontwarn java.awt.**
