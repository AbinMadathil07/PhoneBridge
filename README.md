# PhoneBridge

Make and take your Android phone's calls on your Mac. Dial, answer and hang up
from the Mac, and talk through its microphone and speakers or a headset. Your
calls still go through the phone's own SIM and carrier.

<p align="center">
  <img src="docs/images/main.png" width="250" alt="The main window: phone status, call audio status and the keypad">
  <img src="docs/images/call.png" width="250" alt="A call in progress with its audio on the Mac">
  <img src="docs/images/settings.png" width="250" alt="Settings, including how call audio reaches the phone">
</p>

## What it does

- **Controls calls over Bluetooth**, with nothing to install on the phone: dial
  from the keypad or your keyboard, redial, answer, decline, hang up, send
  keypad tones, hold, and handle a waiting call. It shows caller ID, signal and
  battery, notifies you about incoming and missed calls, and keeps a call
  history.
- **Puts the call's audio on the Mac**: you hear the caller on the Mac, and the
  Mac's microphone goes into the call. The audio reaches the phone over a USB
  cable, the same Wi-Fi network, the phone's hotspot, or Tailscale, and starts
  by itself when a call connects.
- **Stays out of the way**: closing the window keeps PhoneBridge in the menu
  bar, so calls still come through.

## How it works

PhoneBridge connects to the phone as a Bluetooth hands-free device, the way a
car kit does. That carries all the call controls. macOS refuses the Bluetooth
voice link for this role (it answers `kIOReturnUnsupported`), so the audio takes
a different route.

For audio, PhoneBridge uses adb, Android's debugging connection. When a call
starts, it copies a small helper to the phone and runs it with the permissions
adb has, which is how scrcpy runs its server. The helper captures the caller's
voice and plays the Mac's microphone into the call through Android's
call-redirection audio path (Android 13 and later). adb carries this the same
way over a cable, Wi-Fi, a hotspot or a VPN. Nothing is installed on the phone.

## What you need

- **A Mac** with Bluetooth and macOS 13 or later. Developed and tested on macOS 26.
- **An Android phone.** Any phone with Bluetooth calling works for call control.
  For call audio on the Mac, the phone needs Android 13 or later and an audio
  system that supports call redirection. So far this is tested on an iQOO 15
  (Snapdragon, Android 16); **Check phone** in Settings tells you about yours.
- **For call audio:** USB debugging turned on, and adb on the Mac
  (`brew install android-platform-tools`).
- **Optional:** [Tailscale](https://tailscale.com) on both, to use call audio
  from any network.

## Install

Pre-built downloads aren't published yet, so [build it from
source](#building-from-source). Then move `PhoneBridge.app` to Applications and
open it.

## Set up

### 1. Pair the phone

1. Pair the phone in **System Settings › Bluetooth**.
2. Open PhoneBridge and allow Bluetooth when macOS asks. It connects to the
   phone as a hands-free device.
3. If calls don't show up on the Mac, open the Mac's entry in the phone's
   Bluetooth settings and make sure **Calls** (or **Phone calls**) is on.

That's enough to control calls; the conversation itself stays on the phone.

### 2. Turn on call audio

1. On the phone, turn on USB debugging: **Settings › About phone**, tap the
   build number seven times, then **Developer options › USB debugging**.
2. On the Mac, install adb: `brew install android-platform-tools`.
3. Connect the phone with a USB cable. When it asks **Allow USB debugging?**,
   tick **Always allow from this computer** and tap **Allow**.
4. In PhoneBridge, open **Settings › Call audio on this Mac**, switch it on,
   choose how to reach the phone, and press **Check phone**.
5. On the first call, macOS asks for microphone access, and for local network
   access if you use a wireless connection. Allow both.

### Choosing a connection

| Option | Use it when | Good to know |
|---|---|---|
| **Automatic** | You want PhoneBridge to choose | Uses the cable when it's plugged in, otherwise the hotspot, a saved Wi-Fi address, then Tailscale. |
| **USB cable** | You're at your desk | Most reliable, lowest delay, and it charges the phone. |
| **Same Wi-Fi network** | The phone and Mac share a network | Press **Set up wireless** once with the cable plugged in, and again whenever the phone restarts. Some routers keep devices apart ("AP" or "client isolation"); use the hotspot or Tailscale there. |
| **The phone's hotspot** | You have no shared Wi-Fi | Join the phone's hotspot from the Mac's Wi-Fi menu. A Mac on wired internet keeps using it. Set up wireless with the cable after each phone restart. |
| **Tailscale** | You're anywhere, even on different networks | Install Tailscale on both and sign in to the same account. Set up wireless with the cable after each phone restart. There's a little more delay when Tailscale has to relay. |
| **An address I type** | Anything else that reaches the phone's adb port | For example another VPN's address, with port 5555 unless you changed it. |

**Set up wireless** makes the phone's adb also listen on Wi-Fi (port 5555)
until the phone restarts. The phone still has to approve each computer, but only
use this on networks you trust.

## Using it

- Dial with the keypad or by typing, and press Enter to call. In **Recents**,
  click a call to put its number on the keypad, or its phone button to call
  straight back.
- For an incoming call, the window comes forward and macOS shows a
  notification. Answer or decline from the Mac or the phone.
- During a call: **Keypad** sends tones, **Hold** holds and resumes, **Mac
  audio** turns call audio on or off, and **End** hangs up.
- **Start** on the main screen connects call audio ahead of time and keeps it
  ready for every call until you press **Stop**. The helper notices calls on
  the phone by itself, so this works even while Bluetooth is disconnected.
- **Use a headset.** PhoneBridge doesn't cancel echo yet, so with the Mac's own
  speakers the caller may hear themselves.

## Troubleshooting

| Problem | What to do |
|---|---|
| “No route to host” on a wireless connection | macOS is blocking local network access for whichever app started adb. Allow PhoneBridge in **System Settings › Privacy & Security › Local Network**, then press **Restart adb**. |
| “refused the connection” | Wi-Fi debugging switched off when the phone restarted. Plug in the cable and press **Set up wireless**. |
| “didn't answer” on Wi-Fi | The router may keep devices apart. Use the phone's hotspot or Tailscale. |
| “hasn't allowed this Mac” | Unlock the phone and accept the USB debugging prompt. |
| The caller can't hear you | The phone may not accept audio into calls. **Check phone** tells you. |
| You can't hear the caller | Check the speaker setting, and that the call screen says “Talking through this Mac”. |
| The caller hears you twice | The phone's own mic picks you up too. Keep the phone away, or try **Mute the phone's own microphone** (experimental). |
| Bluetooth won't connect | Turn Bluetooth off and on, on both devices. If that doesn't help, remove the phone and pair again. |

The **Log** tab shows what the phone reports over Bluetooth and every call-audio
step, which helps with anything not listed here.

## Privacy

- No accounts and no servers: everything stays on your Mac and phone. If you
  use Tailscale, it carries traffic between your own devices.
- Call history and settings are in `~/Library/Application Support/dev.abin.phonebridge/`,
  and logs are in `~/Library/Logs/dev.abin.phonebridge/`. The log files leave
  out phone numbers and addresses.
- PhoneBridge doesn't record calls. On the phone it leaves only its helper file,
  which you can delete with `adb shell rm /data/local/tmp/phonebridge-helper.jar`.

## Building from source

You need Xcode Command Line Tools (`xcode-select --install`), Rust (via
[rustup](https://rustup.rs)), and Node.js 18 or later for the Tauri CLI.

```sh
git clone https://github.com/AbinMadathil07/PhoneBridge.git
cd PhoneBridge
npm install                  # the Tauri CLI
npm run build                # creates target/release/bundle/macos/PhoneBridge.app
cargo test --workspace
cargo clippy --workspace --all-targets
```

During development, `cargo run -p phonebridge` starts the app straight from the
terminal. macOS then asks your terminal app, rather than PhoneBridge, for
Bluetooth and microphone access.

### The phone-side helper

The helper's Java source is in `android/helper/`. A prebuilt
`android/helper/phonebridge-helper.jar` is committed and embedded into the app
at build time, so building the Mac app needs no Java. After changing the Java
code, run `scripts/build-android-helper.sh`. It needs JDK 17 or later and the
Android SDK's platform and build-tools; set `JAVA_HOME` and `ANDROID_HOME` if
the script can't find them.

### Checking a phone without the app

```sh
# Bluetooth hands-free: connect, read the phone's status, try the voice link.
cargo run -p hfp --example probe -- --audio --listen 60

# Call audio: connect the chosen way and report each step (audio flows during a call).
cargo run -p callaudio --example session -- automatic 30
```

### Project layout

| Path | What's there |
|---|---|
| `app/` | The Tauri app: the Bluetooth link and call state (`service.rs`), call audio (`audio.rs`), window commands, menu bar, settings and history |
| `ui/` | The window (HTML, CSS, JavaScript) |
| `crates/hfp/` | Bluetooth Hands-Free Profile, hands-free role, for macOS (IOBluetooth through objc2) |
| `crates/callaudio/` | adb, finding the phone, call-audio sessions, resampling and buffering |
| `android/helper/` | The phone-side helper, run with `app_process` |
| `scripts/` | Icon and helper build scripts |

### Shipping your own builds

- Builds are ad-hoc signed. For public downloads, sign them with a Developer ID
  and notarize them; Tauri reads `APPLE_SIGNING_IDENTITY`, `APPLE_ID`,
  `APPLE_PASSWORD` and `APPLE_TEAM_ID`.
- If you distribute a fork, change `identifier` in `app/tauri.conf.json`.
- adb isn't bundled. PhoneBridge looks for it in Homebrew, the Android SDK and
  your `PATH`, or wherever `PHONEBRIDGE_ADB` points.

## Known limits

- Call audio needs USB debugging: macOS won't carry it over Bluetooth for this role.
- Tested on one phone so far. Phones whose audio system lacks call redirection
  get call control only, or audio in one direction.
- No echo cancellation yet, so use a headset.
- The audio link is 16 kHz, about the quality of a normal phone call.
- Wireless adb switches off whenever the phone restarts.
- Callers appear as numbers; names aren't shown yet.

## Roadmap

- Caller names and the phone's call log over Bluetooth (PBAP)
- Reading and sending SMS over Bluetooth (MAP)
- Echo cancellation, so the Mac's built-in speakers work well
- An Android companion app for notifications, clipboard and files

## Contributing

Issues and pull requests are welcome. Please run the tests and Clippy first,
and say which phone and macOS version you tried.

## Licence

PhoneBridge is licensed under either of

- the [Apache License, Version 2.0](LICENSE-APACHE), or
- the [MIT License](LICENSE-MIT)

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in PhoneBridge by you, as defined in the Apache-2.0 license, shall
be dual licensed as above, without any additional terms or conditions.

## Acknowledgements

- [jensb1/handsfree](https://github.com/jensb1/handsfree) documented that
  macOS 26 refuses the Bluetooth voice link for the hands-free role.
- [scrcpy](https://github.com/Genymobile/scrcpy) showed how to run code on the
  phone with adb's permissions, and its community explored putting audio into
  calls.
- Icons are [Material Design icons](https://fonts.google.com/icons) by Google,
  under the Apache License 2.0.
- Built with [Tauri](https://tauri.app), [objc2](https://github.com/madsmtm/objc2)
  and [cpal](https://github.com/RustAudio/cpal).
