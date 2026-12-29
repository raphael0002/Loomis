# Rust finds these by name.
-keep class com.loomis.mobile.core.Native { *; }
-keep interface com.loomis.mobile.core.Host { *; }
-keepclassmembers class * implements com.loomis.mobile.core.Host {
    public void reply(long, byte[]);
    public void event(byte[]);
    public void browse(java.lang.String);
    public java.lang.String googleSheet(java.lang.String, java.lang.String);
    public java.lang.String secret(java.lang.String);
    public void keep(java.lang.String, java.lang.String);
}
# LiveKit's own choice of where the sound goes, left out in build.gradle.kts.
-dontwarn com.twilio.audioswitch.**
