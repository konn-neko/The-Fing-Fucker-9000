# Lantern for Android

This folder contains the native Android app. It is a small WebView shell around
the same Rust agent that runs on Linux and Windows: the agent, its database,
scanner and web UI all run inside the app process on a loopback port
(`127.0.0.1:<ephemeral>`), so the app works offline and keeps its data in the
app's private `filesDir`.

## What is included

- `app/src/main/java/dev/lantern/agent/NativeBridge.kt` — Kotlin bindings for the
  Rust JNI library (`crates/lantern-android`): starts and stops the embedded
  agent and reads its scan and schedule state.
- `app/src/main/java/dev/lantern/agent/MainActivity.kt` — starts the embedded
  agent, shows the web UI in a WebView, handles safe-area insets, back button
  and error/retry screens. External links open in the system browser.
- `app/src/main/java/dev/lantern/agent/AndroidBridge.kt` — the small
  `window.LanternAndroid` bridge used by the background card (enabled and
  running state, notification permission, open notification settings,
  battery-optimisation state and the allow prompt).
- `app/src/main/java/dev/lantern/agent/LanternService.kt` — shared background
  state (`LanternBackground`) and the optional foreground service
  (`specialUse`) that keeps the agent alive in the background and shows its
  ongoing notification with a **Turn off** action. It holds the partial wake
  lock (`Lantern:scan`) only while a scan runs and sets one alarm for the next
  scheduled scan.
- `app/src/main/java/dev/lantern/agent/AgentEvents.kt` — callback from the
  Rust agent (JNI) when a scan or schedule changes, so the service can take
  and release the wake lock and update the alarm.
- `app/src/main/java/dev/lantern/agent/BootReceiver.kt` — starts the optional
  background service after the phone finishes booting when **Keep running in
  the background** is on.
- `app/src/main/AndroidManifest.xml` — network, Wi-Fi state, multicast,
  nearby-Wi-Fi, foreground-service, wake-lock, exact-alarm, notification,
  battery-optimisation-exemption and boot-completed permissions, plus the
  `BootReceiver`. Cleartext HTTP is allowed only for `127.0.0.1` and
  `localhost` (`res/xml/network_security_config.xml`).
- `app/src/main/res/` — adaptive launcher icon (lantern + signal waves), light
  theme, colors and the status-bar notification icon.
- No AndroidX or Google Play dependencies. Only the platform WebView, the
  Android SDK and the Rust `.so` are used.

## Build the APK

On a Linux machine with Rust, JDK 17+, Android SDK + NDK and Node.js 20+.
When `JAVA_HOME` is not set, the script looks for a local JDK 17+ in
`~/.jdks` (for example `~/.jdks/temurin-17`) or `/usr/lib/jvm`. It also finds
the SDK at `~/Android/Sdk` and the newest NDK in the SDK.

```bash
# From the repository root
export ANDROID_HOME="$HOME/Android/Sdk"
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.0.12077973"   # any recent NDK

scripts/build-android.sh                  # debug APK (installable, debug-signed)
BUILD_TYPE=release scripts/build-android.sh
```

The script:

1. Installs `cargo-ndk` and the Rust targets (`aarch64-linux-android`,
   `armv7-linux-androideabi`, `x86_64-linux-android`) if missing.
2. Builds `web/` so the UI is embedded in the native library.
3. Cross-compiles `crates/lantern-android` in **release mode** into
   `android/app/src/main/jniLibs/<abi>/liblantern_android.so`, so the web UI is
   always embedded inside the app. `BUILD_TYPE` only changes how the APK is
   packaged and signed.
4. Runs Gradle (`./gradlew assembleDebug` or `assembleRelease`).
5. Copies the APK to `dist/lantern-android-debug.apk` (or `-release.apk`).

Useful environment variables:

| Variable | Default | Meaning |
| --- | --- | --- |
| `BUILD_TYPE` | `debug` | APK type: `debug` (debug-signed, installable) or `release`; the Rust library is always built in release mode |
| `ANDROID_ABIS` | `arm64-v8a armeabi-v7a x86_64` | ABIs to build (keep `arm64-v8a` for phones, `x86_64` for emulators) |
| `SKIP_WEB` | `0` | Set to `1` to reuse an existing `web/dist` |
| `ANDROID_HOME` | `$HOME/Android/Sdk` | Android SDK location |
| `ANDROID_NDK_HOME` | newest under `$ANDROID_HOME/ndk` | Android NDK location |

Install on a device with USB debugging:

```bash
"$ANDROID_HOME/platform-tools/adb" install -r dist/lantern-android-debug.apk
```

### Try it on an emulator

Install the emulator and an x86_64 system image, create a virtual phone once,
then boot it, wait for Android to finish starting, and install the debug APK:

```bash
export JAVA_HOME="${JAVA_HOME:-$HOME/.jdks/temurin-17}"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Android/Sdk}"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"

sdkmanager "emulator" "system-images;android-35;default;x86_64"
echo no | avdmanager create avd -n lantern_test \
  -k "system-images;android-35;default;x86_64" -d pixel_6

emulator -avd lantern_test -no-window -no-audio \
  -no-boot-anim -gpu swiftshader_indirect &
adb wait-for-device
until [ "$(adb shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')" = "1" ]; do sleep 2; done
adb install -r dist/lantern-android-debug.apk
adb shell am start -n dev.lantern.agent.debug/dev.lantern.agent.MainActivity
```

Remove `-no-window` to see the emulator window. The debug package name ends in
`.debug`; the release package is `dev.lantern.agent`.

For a signed release APK, create `android/keystore.properties` (ignored by git),
then run `BUILD_TYPE=release scripts/build-android.sh` again:

```properties
storeFile=/absolute/path/to/release.jks
storePassword=...
keyAlias=...
keyPassword=...
```

Use your own keystore for real releases and keep it outside the repository.
Never use the temporary test key from the emulator check for publishing.

## Use the app

1. Open **Lantern**. The first start shows *Starting the local agent…*, then the
   web UI loads from `http://127.0.0.1:<port>/`.
2. Create the admin account on first run. Data stays in the app's private
   storage; clearing app data resets it.
3. Use it like any other agent: dashboard, devices, scans, network tools,
   STUN & NAT, speed test, activity, settings and relay.
4. To view this phone from a relay portal, create an agent in the portal and
   copy its relay URL and enrollment token. Open **Settings → Relay** inside
   the app, paste both values, and press **Save & connect**. The phone then
   appears online in the portal fleet.
5. External links (for example documentation) open in the system browser.
   JSON export uses a browser download; it may not save from inside the WebView.

## Background running (optional)

Long scans and scheduled monitoring normally stop when Android closes the app.
To keep them running, open **Settings → General → Background running** and turn
on **Keep running in the background**. The switch is off by default.

- On first use, Android 13+ asks to allow notifications. Allow them so the
  ongoing **Lantern is running** notification is visible. If notifications are
  blocked for the app or for the **Background running** channel, the card shows
  a warning and a **Notification settings** button.
- The card also shows a **Battery optimisation** row. **Allowed** (green)
  means Android lets Lantern run without battery limits. **Limited** with an
  **Allow** button means Android's battery optimisation (Doze) can pause or
  delay scans and scheduled checks when the screen is off. **Allow** opens
  Android's prompt *Let app always run in background?*; after **ALLOW** the
  row changes to **Allowed** when you return to the app. **DENY** leaves it
  **Limited**. If a device does not offer that prompt, the button opens the
  system battery-optimisation list, then the app's info page. While the switch
  is on and the row is **Limited**, the card also shows a warning that
  background running is on but battery optimisation can still pause scans and
  scheduled checks when the screen is off.
- The card also shows an **Alarms & reminders** row. **Allowed** (green)
  means Android lets Lantern set exact wake-up alarms. **Limited** with an
  **Allow** button means the **Alarms & reminders** special access is off;
  Android 14+ turns it off by default, so scheduled wake-ups fall back to
  inexact alarms and can start late. **Allow** opens the system **Alarms &
  reminders** screen for Lantern. Turn on *Allow setting alarms and
  reminders* there and the row changes to **Allowed** when you return. If a
  device does not offer that screen, the button opens the app's info page.
  On Android 11 and older the row shows **Allowed** without asking. While the
  switch is on and the row is **Limited**, the card shows a warning that
  Android can start scheduled scans late and that **Allow** turns on exact
  wake-ups. Returning to the app re-arms the next alarm with the new timing
  (exact or inexact), even when no scan or schedule changed. Revoking the
  access stops the app; a running background service restarts it with an
  inexact alarm, and the card shows **Limited** again when you reopen
  Lantern.
- While the switch is on, Lantern runs a foreground service with a
  notification. A scan that is running keeps going when you switch apps, press
  Home, or swipe Lantern out of recents. Scheduled scans also keep running.
- Tap the notification to reopen Lantern. Tap **Turn off** in the notification
  to stop the service and remove the notification; if Lantern's screen is not
  open, the embedded agent stops too. Turning the switch off in Settings works
  the same way, except the open app keeps working until you close it.
- The switch is remembered. When it is on, a boot receiver starts the service
  again after the phone finishes booting (after the first unlock if the phone
  has a secure lock screen), so the agent and its scheduled wake-ups resume
  without opening Lantern. After a force-stop, Android does not send that boot
  message; opening Lantern starts the service again because the switch is
  still on.
- The service uses Android's `specialUse` foreground service type
  (`FOREGROUND_SERVICE_SPECIAL_USE`). Publishing on Google Play needs a
  foreground service declaration in Play Console.
- While the switch is on, Lantern holds a partial wake lock (`Lantern:scan`)
  only while a scan is queued or running, plus a brief startup or alarm
  wake-up window (up to 15 s while the agent starts, or 2.5 s while a due scan
  is woken). It releases the lock when idle so the phone can sleep between
  scans. A scan that starts from the UI, the API or a schedule takes the lock,
  and the lock is released when the scan ends.
- For each scheduled scan, the service sets one wake-up alarm for the next run
  time. When the alarm fires, the service holds the CPU awake, wakes the
  agent's scheduler so the due scan starts, and keeps the lock until that scan
  ends. Creating, changing, pausing or deleting schedules updates or cancels
  the alarm; turning the switch off cancels it, and a stale alarm or a restart
  while the switch is off stops the service again without taking the lock.
- Alarm timing: the app declares `SCHEDULE_EXACT_ALARM` and uses an exact
  wake-up alarm when Android allows it (the card's **Alarms & reminders** row
  is **Allowed**). On Android 14+ the **Alarms & reminders** special access
  is off by default, so Lantern falls back to an inexact alarm
  (`setAndAllowWhileIdle`). That alarm still fires when the phone is idle, but
  Android may deliver it later than the requested time: on the emulator its
  window was about 40 s to over 3 minutes, yet every inexact test wake-up
  fired within 2 s of the due time. Tap **Allow** on the card (or use Settings →
  Apps → Special app access → Alarms & reminders) to turn on exact timing.
  With the access on, the alarm is exact (`window=0`). In the emulator's
  screen-off and forced deep Doze runs, Android still delivered the wake-up
  about 1.8 s after the due time (the emulator's wake latency), and the scan
  started within 2 ms of that wake-up.
- Deep Doze can block network work unless the **Battery optimisation** row is
  **Allowed** (tap **Allow** on the card). On the emulator, scans still
  finished in forced deep Doze without the exemption (see below).
- Foreground service priority does not bypass battery optimisation (Doze).
  With the screen off and forced deep Doze on the emulator, the agent, a
  running scan and alarm-woken scheduled scans kept going without exemption
  (see below).
  Real phones can still sleep the CPU or apply vendor battery saving, so for
  always-on, screen-off monitoring, tap **Allow** on the card (or allow
  Lantern to run without battery optimisation in Android settings).

## Limits and notes

- The debug and release APKs **were built and checked** with JDK 17
  (Temurin 17.0.21.1), Android SDK Platform 35, Build-Tools 35.0.0 and NDK
  27.0.12077973, with no Kotlin warnings. `apksigner` and `zipalign` checks
  passed for the debug APK and for a release APK signed through
  `android/keystore.properties` with a temporary 2048-bit RSA test key (APK
  Signature Scheme v2, 16 KB page alignment). The release APK is unsigned
  unless `android/keystore.properties` exists. Both APKs contain
  `liblantern_android.so` for `arm64-v8a`, `armeabi-v7a` and `x86_64`.
- The debug APK **was installed and tested end to end** on a headless Android
  15 (API 35) x86_64 emulator from a clean install: first launch, first-run
  admin setup, a Balanced scan (5 devices, 7 open ports in 8.0 s), the Devices
  page, and a force-stop plus cold start that kept the login session and data.
  Testing found and fixed an Android 15 startup crash in `MainActivity` and
  removed blocked ARP/route lookups. The final build produced no app crashes,
  app-related system denials, or browser console errors. That run used the
  debug build from before the WebView debugging line below; the rebuilt debug
  APK passed signature and alignment checks.
- The release APK (`dev.lantern.agent`, non-debuggable) **was installed and
  tested end to end** on the same emulator after uninstalling the app for
  fresh data: first-run admin setup, a Balanced scan (5 devices, 7 open ports
  in 8.1 s), and a force-stop plus cold start that kept the login session,
  scan history and devices. No app crashes, ANRs or app-related system denials
  occurred. Physical phones, ARM devices, older Android versions and release
  signing with a real production keystore were not tested; background battery
  limits still need a real device check.
- The optional background service **was tested end to end** on the same
  emulator with the debug APK, and the main flow was repeated on a release APK
  signed with a temporary test key:
  - Turning on **Keep running in the background** showed the Android 13+
    notification permission dialog; while permission was pending the card
    showed the warning. After **Allow**, `LanternService` ran in the foreground
    (`specialUse`, notification id 4201) with the ongoing notification and the
    card showed **On**. (A foreground notification posted while the permission
    was still pending is dropped by Android, so the app posts it again after
    the grant.)
  - A Deep scan started in the UI and left running while the app was on the
    Home screen finished in the background (20.6 s, 5 devices).
  - After swiping Lantern out of recents (task removed, activity destroyed),
    the process, foreground service and notification stayed, and a second Deep
    scan finished (20.6 s, 5 devices, same PID).
  - A one-minute scheduled Quick scan started at +61 s and finished at +63 s
    with the Lantern task removed (5 devices, 6.3 s); the schedule's last-run
    time was updated.
  - Tapping the notification reopened Lantern on the same process. **Turn off**
    in the notification stopped the service and removed the notification; with
    no UI open it also stopped the embedded agent, and with the UI open the app
    kept working and the card switched to **Off**. Turning the switch off in
    Settings stopped the service and notification but kept the open app
    working. Returning to the app did not restart a running service whose
    notification was still visible.
  - With notifications revoked, the card showed the warning and **Notification
    settings** opened the system page for Lantern; granting notifications and
    returning to the app re-posted the notification. The same warning appeared
    when only the **Background running** channel was blocked; returning to the
    app did not restart the service, and re-enabling the channel re-posted the
    notification. When the system killed the process on revoke, the sticky
    service restarted it and the agent came back.
  - The switch was remembered and the service re-armed after a force-stop and
    cold start. With the switch off, closing the app stopped the agent.
  - On the final release APK (`dev.lantern.agent`, signed with the temporary
    test key, fresh install and first-run setup): after notifications were
    allowed, the switch ran the service in the foreground with notification id
    4201 and no wake lock held at idle. A one-minute Quick schedule ("Release
    wake") with the screen off and the app in the background started 1.7 s
    after its due time through the alarm; the `Lantern:scan` lock was held for
    the 5.7 s scan (5 devices, no error) and released when it ended; the next
    alarm was set 60 s ahead. Turning the switch off stopped the service,
    removed the notification, cancelled the alarm and released the lock while
    the open app kept working; closing the app stopped the agent. An earlier
    release build also passed the UI scan on the Home screen (6.6 s, 5
    devices, same PID) and the permission dialog and notification flows above.
    The release APK in `dist/` was rebuilt unsigned after the test key was
    removed.
  - Screen off and deep Doze (emulator): with the switch on and Lantern **not**
    exempt from battery optimisation, the screen was turned off, the battery
    was set to unplugged and Android's deep idle was enabled and forced
    (`deep=IDLE`, `mWakefulness=Asleep`, `Device idle: true`).
    - The foreground service stayed up (same process and PID, notification
      present) and the agent kept answering `/api/health`. No `Lantern:scan`
      wake lock was held while idle; apart from the 34 ms startup window and
      brief alarm wake-ups, the lock was held only while a scan ran.
      Android's network policy listed the app as `procState=FGS` with Doze not
      blocking it (`effective=NONE`).
    - A Deep scan started through the local API with the screen off in forced
      deep Doze held the lock for its full 20.2 s (5 devices, 3 open ports, no
      error) and released it when the scan finished.
    - With the screen off and the app in the background (not forced idle), two
      alarm-woken one-minute runs with the agent's 10-second scheduler tick
      shifted past the due time started 0.5 s and 2.0 s after due (Quick scans
      of 6.2 s and 7.6 s, 5 devices, no error); the lock was held only for
      each scan and released when it ended.
    - In forced deep Doze, an alarm-woken one-minute schedule ("Alarm path")
      started its Quick scan 9 ms after the due time; the lock was held for the
      7.6 s scan (5 devices, no error), released when it ended, and the next
      alarm was set 60 s ahead. In a second forced-Doze run, the alarm-started
      scan began 1.5 s after due and held the lock for 6.2 s.
    - After waking, turning the switch off stopped the service, removed the
      notification, cancelled the alarm and released the lock; closing the app
      stopped the agent. No app crashes or ANRs.
  - Battery optimisation (debug APK, fresh install, not exempt): the card
    showed **Battery optimisation — Limited** with an **Allow** button. After
    the switch was turned on it added the warning that battery optimisation
    can still pause scans and scheduled checks when the screen is off, with the
    service and notification still on. **Allow** opened Android's
    prompt *Let app always run in background?* (**DENY** / **ALLOW**); a rapid
    double-click opened only one prompt. **DENY** left the package out of
    Android's allowlist and the card **Limited**. **ALLOW** added
    `user,dev.lantern.agent.debug` to
    `dumpsys deviceidle whitelist`; when the prompt closed and Lantern
    resumed, the card showed **Allowed** with no warning and no **Allow**
    button. That state survived a force-stop and cold start (the service
    re-armed). Removing the app from the allowlist in the system and returning
    to Lantern showed **Limited** and **Allow** again; with the switch off no
    warning strip was shown. The same flow passed on the release APK
    (`dev.lantern.agent`, temporary test key): **Limited**, warning after the
    switch on, **DENY** stayed **Limited**, **ALLOW** switched to **Allowed**
    with the service and notification still running. The same
    **Allow** → **ALLOW** flow also worked with the switch off, leaving the
    switch off and the row **Allowed**. No app crashes or ANRs. The fallback
    screens (battery-optimisation list, app info page) were not exercised
    because the emulator showed the direct prompt.
  - Alarms & reminders (debug APK, fresh install, Android 15; the access is
    off by default, `cmd appops get … SCHEDULE_EXACT_ALARM` reported the
    default mode): the card showed **Alarms & reminders — Limited** with an
    **Allow** button, and after the background switch was turned on it added
    a warning that Alarms & reminders is off and scheduled scans can start
    late. **Allow** opened Android's **Alarms & reminders** screen for Lantern
    (*Allow setting alarms and reminders*). Turning the switch on there
    changed the app-op to `allow`; pressing Back updated the card to
    **Allowed** with no warning and no **Allow** button, and re-armed the
    existing next alarm from an inexact window (about 3 minutes left) to
    `window=0 exactAllowReason=permission` without any scan or schedule
    change. Revoking the access in the system screen made the app-op `deny`
    and Android stopped the app process (`schedule_exact_alarm revoked`); the
    sticky foreground service restarted the agent, the next alarm became
    inexact again (window about 2 minutes), and the card showed **Limited**
    and the warning when Lantern was reopened.
  - Exact scheduled wakes (debug APK, same emulator): with the access granted
    through the in-app **Allow** button and the screen off, a one-minute Quick
    schedule whose scheduler tick was shifted past the due time was woken by
    the exact alarm: the scan started 1.8 s after due (6.3 s, 5 devices, no
    error), the `Lantern:scan` lock was held only for the scan and released,
    and the next alarm was set 60 s ahead, exact. The same flow in forced deep
    Doze (`deep=IDLE`, screen asleep, battery unplugged before the due time)
    started the scan 1.8 s after due (6.3 s, 5 devices, no error), held the
    lock only for the scan (6.26 s) and kept `deep=IDLE`; the next alarm was
    exact. With the switch off and the access revoked, the card showed
    **Off**, **Limited** and **Allow** with no warning strip, no service,
    alarm or lock, and the app stayed stopped after the revoke. On the rebuilt
    debug APK with the double-tap guard, **Allow** with the switch off opened
    one system screen (a rapid double tap created only one Settings activity
    record) and changed the row to **Allowed** while the switch stayed **Off**
    and no service or alarm started. No app crashes or ANRs. The fallback
    app-info screen was not exercised because the emulator showed the direct
    screen.
  - Boot restart (emulator, Android 15; run with 6 emulated cores and 6 GB
    RAM): with the switch on and a one-minute Quick schedule ("Boot wake"),
    the emulator was rebooted without opening Lantern. Android started the app
    for `{dev.lantern.agent.debug/dev.lantern.agent.BootReceiver}`; within 3 s
    after boot completed the foreground service was back (notification id
    4201) and the embedded agent answered `/api/health` with 200. The
    `Lantern:scan` lock was held for 34 ms during startup and released while
    idle, and one alarm was set for the next run. Without any outside traffic,
    the scheduled Quick scan started 1.0 s after its due time (6.2 s, 5
    devices, no error); the lock was held only for the scan, released when it
    finished, and the next alarm was set 60 s ahead. With the switch off, the
    boot broadcast reached the receiver but no service, notification, alarm,
    wake lock or agent started, and opening Lantern showed **Off**. After a
    force-stop (`stopped=true` saved), a reboot sent no boot broadcast and
    nothing started; opening Lantern re-armed the service (switch still
    **On**). Android saves the force-stopped state a few seconds after
    `am force-stop` (on the emulator it was missing on disk after 1 s and
    present after 17 s); a reboot before it is saved still delivered the boot
    broadcast and started the service (seen after about 7 s), while a later
    reboot skipped it. The emulator has a swipe lock only, so boot delivery
    after a secure lock-screen unlock was not tested. On a signed release APK
    (`dev.lantern.agent`, temporary test key): a reboot started the service
    3 s after boot completed (21 s after reboot) with notification and
    `/api/health` 200 before the app was opened; after signing in, the card
    showed **On**. No app crashes or ANRs.
  - The emulator never suspends the CPU the way a phone does, so real
    screen-off CPU sleep, vendor battery managers and battery use still need a
    physical-device check. To exercise the alarm path on the emulator, the
    agent's 10-second scheduler tick was shifted past the due time (by creating
    a disabled schedule a few seconds before it), so the scan could only start
    through the alarm; `dumpsys power` wake-lock history and the scan
    timestamps showed when the lock was held.
  - In the main wake-lock, Doze, boot and release runs above, exact-alarm
    access was off, so those alarms were inexact (window about 40 s). The
    **Alarms & reminders** flow later turned the access on through the in-app
    **Allow** button; that alarm was exact (`window=0`). Even then, the
    emulator delivered the screen-off and forced deep Doze wake-ups about
    1.8 s after the due time. Real phones were not tested: without the access,
    a real phone in Doze can deliver an inexact alarm much later than the
    emulator runs showed.
  - The **Allow** button uses Android's direct exemption request
    (`REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`). Google Play restricts that
    permission to apps whose core function needs it; without that exemption,
    the button's fallback (the system battery-optimisation list) is the
    alternative.
- WebView remote debugging stays on for debug builds and is turned off for
  release builds in `MainActivity` (defense in depth; it is already off by
  default for non-debuggable apps). On `userdebug`/`eng` Android system images
  (including the test emulator) Android ignores that call and always allows
  WebView DevTools for every app, so the debug socket is visible there even
  for release builds.
- Android restricts raw ICMP and low-level Wi-Fi details for normal apps.
  Port scans, mDNS/SSDP discovery, HTTP fingerprinting, DNS, WHOIS, STUN and
  speed tests work with normal permissions. Android blocks normal apps from
  reading the ARP/neighbour table (`/proc/net/arp` and `ip neigh`) and the
  route table, so ARP discovery, MAC addresses and the default gateway are
  unavailable there; Lantern skips those reads and uses ping/TCP probing, mDNS
  and SSDP instead. Ping/traceroute use the system binaries when present and
  otherwise report a clear error.
- Android may pause or stop background apps to save battery. Turn on
  **Settings → General → Background running** to keep the agent, long scans
  and scheduled monitoring running with a foreground-service notification.
  Lantern holds a partial wake lock (`Lantern:scan`) only while a scan runs
  (plus brief startup and alarm wake-up windows) and releases it when idle, so
  the phone can sleep between scans. It sets one
  wake-up alarm for the next scheduled scan; the alarm wakes the CPU, starts
  the due scan and keeps the lock until the scan ends. On Android 14+ the
  card's **Alarms & reminders** row shows **Limited** and an **Allow** button
  when exact alarms are off (the default); **Allow** opens Android's
  **Alarms & reminders** screen for Lantern, and returning to the app re-arms
  the next alarm as exact. Without the access the alarm is inexact and can be
  late. Tap **Allow** on the card (or disable battery optimisation for Lantern
  in Android settings) so Doze does not block network work. Real phones can
  still sleep the CPU or apply vendor battery saving, so battery limits still
  need a real-device check.
- The UI is a WebView: dark mode follows the app's own appearance setting, not
  the system theme. Appearance, feature flags and all pages are the same as the
  desktop web UI.
- A full, always-on Android experience today is also possible with **Termux**:
  run `install.sh` inside Termux to build and run the CLI agent with
  `termux-services` support (see the main README).
