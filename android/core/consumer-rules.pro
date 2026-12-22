# JNA and the generated bindings find each other by name.
-keep class com.sun.jna.** { *; }
-keep class app.keepasszero.ffi.** { *; }
-dontwarn java.awt.**
