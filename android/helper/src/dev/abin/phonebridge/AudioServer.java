package dev.abin.phonebridge;

import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.net.LocalServerSocket;
import android.net.LocalSocket;
import android.os.SystemClock;

import java.io.IOException;
import java.lang.reflect.InvocationTargetException;
import java.nio.charset.StandardCharsets;

/**
 * Serves call audio to the Mac over an abstract local socket, reached through
 * {@code adb forward} (USB, Wi-Fi, the phone's hotspot or a VPN alike).
 *
 * The Mac may connect before a call is live, for instance while the phone is
 * still ringing. A watcher follows the phone's audio mode and opens the
 * call's audio only while a call is in progress, telling the Mac with CALL
 * frames, so audio is ready the moment the call connects.
 */
final class AudioServer {
    /** The Mac connects right after READY; give up if it never does. */
    private static final long ACCEPT_TIMEOUT_MS = 20_000;
    private static final long MODE_POLL_MS = 100;
    /** AudioManager.MODE_CALL_SCREENING and MODE_CALL_REDIRECT (API 30 / 33). */
    private static final int MODE_CALL_SCREENING = 4;
    private static final int MODE_CALL_REDIRECT = 5;

    private static volatile boolean accepted;

    private AudioServer() {
    }

    static void serve(String socketName, int prebufferMs, boolean muteMic) throws Exception {
        LocalServerSocket server = new LocalServerSocket(socketName);
        exitUnlessConnectedWithin(ACCEPT_TIMEOUT_MS);
        System.out.println("READY " + Protocol.VERSION);
        System.out.flush();
        LocalSocket client = server.accept();
        accepted = true;
        server.close();

        Protocol.Channel channel = new Protocol.Channel(client.getInputStream(), client.getOutputStream());
        channel.sendText(Protocol.HELLO, "PhoneBridge " + Protocol.VERSION + " "
                + Protocol.SAMPLE_RATE + " " + Protocol.FRAME_MS);
        CallWatcher watcher = new CallWatcher(channel, prebufferMs, muteMic);
        PhoneCalls calls = startPhoneCalls(channel);
        try {
            watcher.start();
            receiveFromMac(channel, watcher);
        } finally {
            if (calls != null) {
                calls.stop();
            }
            watcher.stop();
            client.close();
        }
    }

    /** Call reports are extra: without them, call audio still works. */
    private static PhoneCalls startPhoneCalls(Protocol.Channel channel) {
        try {
            PhoneCalls calls = new PhoneCalls(text -> channel.sendText(Protocol.PHONE, text));
            calls.start();
            return calls;
        } catch (Exception error) {
            sendQuietly(channel, Protocol.ERROR, "calls: " + describe(error));
            return null;
        }
    }

    /** Hands the Mac's microphone to the live call, until the Mac disconnects or quits. */
    private static void receiveFromMac(Protocol.Channel channel, CallWatcher watcher) throws IOException {
        while (true) {
            Protocol.Frame frame = channel.receive();
            if (frame == null || frame.type == Protocol.QUIT) {
                return;
            }
            if (frame.type == Protocol.UPLINK) {
                watcher.uplink(frame.payload);
            } else if (frame.type == Protocol.COMMAND) {
                String command = new String(frame.payload, StandardCharsets.UTF_8);
                try {
                    CallControl.run(command);
                } catch (Exception error) {
                    sendQuietly(channel, Protocol.ERROR, "command: " + describe(error));
                }
            }
        }
    }

    private static void exitUnlessConnectedWithin(long timeoutMs) {
        Thread watchdog = new Thread(() -> {
            try {
                Thread.sleep(timeoutMs);
            } catch (InterruptedException ignored) {
                return;
            }
            if (!accepted) {
                System.out.println("ERROR the Mac didn't connect within " + timeoutMs / 1000 + " s");
                System.exit(2);
            }
        }, "accept-watchdog");
        watchdog.setDaemon(true);
        watchdog.start();
    }

    static String describe(Throwable error) {
        Throwable cause = error instanceof InvocationTargetException && error.getCause() != null
                ? error.getCause() : error;
        String message = cause.getMessage();
        return message == null ? cause.getClass().getSimpleName() : message;
    }

    static boolean isCallMode(int mode) {
        return mode == AudioManager.MODE_IN_CALL || mode == MODE_CALL_SCREENING || mode == MODE_CALL_REDIRECT;
    }

    /** Opens the call's audio when a call starts and closes it when it ends. */
    private static final class CallWatcher implements Runnable {
        private final Protocol.Channel channel;
        private final int prebufferMs;
        private final boolean muteMic;
        private volatile boolean running = true;
        private volatile LiveCall live;
        private Thread thread;

        CallWatcher(Protocol.Channel channel, int prebufferMs, boolean muteMic) {
            this.channel = channel;
            this.prebufferMs = prebufferMs;
            this.muteMic = muteMic;
        }

        void start() {
            thread = new Thread(this, "call-watcher");
            thread.start();
        }

        void uplink(byte[] pcm) {
            LiveCall current = live;
            if (current != null) {
                current.uplink(pcm);
            }
        }

        @Override
        public void run() {
            try {
                AudioManager audio = ShellRuntime.install().getSystemService(AudioManager.class);
                while (running) {
                    boolean inCall = isCallMode(audio.getMode());
                    if (inCall && live == null) {
                        live = LiveCall.open(channel, prebufferMs, muteMic);
                        channel.sendText(Protocol.CALL, "1");
                    } else if (!inCall && live != null) {
                        closeLive();
                        channel.sendText(Protocol.CALL, "0");
                    } else if (live != null) {
                        live.followMac(SystemClock.elapsedRealtime());
                    }
                    Thread.sleep(MODE_POLL_MS);
                }
            } catch (InterruptedException stopping) {
                Thread.currentThread().interrupt();
            } catch (Exception error) {
                try {
                    channel.sendText(Protocol.ERROR, "watcher: " + describe(error));
                } catch (IOException macGone) {
                    System.out.println("ERROR watcher: " + describe(error));
                }
            } finally {
                closeLive();
            }
        }

        void stop() {
            running = false;
            if (thread != null) {
                thread.interrupt();
                try {
                    thread.join(2000);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                }
            }
        }

        private void closeLive() {
            LiveCall current = live;
            live = null;
            if (current != null) {
                current.close();
            }
        }
    }

    /** One live call: the caller's voice out, the Mac's microphone in. */
    private static final class LiveCall {
        private final Protocol.Channel channel;
        private final Downlink downlink;
        private final int prefillFrames;
        private final int bufferBytes;
        /** Set when the "mute the phone's own microphone" setting is on. */
        private final PhoneMic phoneMic;
        /** Keeps the microphone watchdog independent of blocking uplink track writes. */
        private final Object micLock = new Object();
        private final UplinkRecovery recovery = new UplinkRecovery();
        private final UplinkRoute route = new UplinkRoute();
        private boolean routeProblemReported;
        private boolean micProblemReported;
        private AudioTrack track;
        private long frames;
        private volatile boolean closed;

        private LiveCall(Protocol.Channel channel, int prebufferMs, boolean muteMic) {
            this.channel = channel;
            this.downlink = new Downlink(channel);
            this.prefillFrames = Math.max(1, prebufferMs / Protocol.FRAME_MS);
            this.bufferBytes = Math.max(Protocol.FRAME_BYTES * 6, prefillFrames * Protocol.FRAME_BYTES * 2);
            this.phoneMic = muteMic ? new PhoneMic() : null;
            if (phoneMic != null) {
                // A helper that was killed can't have given the microphone back.
                setPhoneMicMuted(false);
            }
            try {
                track = CallAudio.openUplink(bufferBytes);
            } catch (Exception error) {
                recovery.unsupported();
                sendQuietly(channel, Protocol.ERROR, "uplink: " + describe(error));
            }
        }

        static LiveCall open(Protocol.Channel channel, int prebufferMs, boolean muteMic) {
            LiveCall call = new LiveCall(channel, prebufferMs, muteMic);
            call.downlink.start();
            return call;
        }

        /** Mutes the phone's own microphone while the Mac's audio goes into the call. */
        void followMac(long now) {
            synchronized (micLock) {
                if (closed || phoneMic == null) {
                    return;
                }
                PhoneMic.Step step = phoneMic.next(now);
                if (step != PhoneMic.Step.NONE) {
                    setPhoneMicMuted(step == PhoneMic.Step.MUTE);
                }
            }
        }

        private void setPhoneMicMuted(boolean muted) {
            try {
                PhoneMic.apply(muted);
            } catch (Exception error) {
                if (!muted) {
                    System.out.println("ERROR unmuting the phone microphone: " + describe(error));
                } else if (!micProblemReported) {
                    micProblemReported = true;
                    sendQuietly(channel, Protocol.ERROR, "mute: " + describe(error));
                }
            }
        }

        synchronized void uplink(byte[] pcm) {
            if (closed || (track == null && !reopen())) {
                return;
            }
            long now = SystemClock.elapsedRealtime();
            boolean connected = isConnected(now);
            if (track == null) {
                return;
            }
            if (connected && phoneMic != null) {
                // Before the write, so the caller never hears both microphones.
                synchronized (micLock) {
                    phoneMic.heardMac(now);
                    followMac(now);
                }
            }
            // The route only comes up while the track plays, so play silence until it does.
            byte[] audio = connected ? pcm : new byte[pcm.length];
            // 16-bit samples: a stray odd byte would shift every later sample.
            int written = track.write(audio, 0, audio.length & ~1);
            if (written < 0) {
                releaseTrack();
                recovery.dropped(SystemClock.elapsedRealtime());
                if (recovery.firstReport()) {
                    sendQuietly(channel, Protocol.STATUS, "uplink: dropped " + written);
                }
                return;
            }
            frames++;
            if (frames == prefillFrames) {
                track.play();
                route.started(SystemClock.elapsedRealtime());
            }
        }

        /** Whether the track reaches the call; gives the track up when it doesn't get there in time. */
        private boolean isConnected(long now) {
            if (route.checkDue(now)) {
                UplinkRoute.State before = route.state();
                UplinkRoute.State state = route.checked(CallAudio.isRoutedIntoCall(track), now);
                if (state == UplinkRoute.State.FAILED) {
                    releaseTrack();
                    recovery.reopenFailed(now);
                    if (!routeProblemReported) {
                        routeProblemReported = true;
                        sendQuietly(channel, Protocol.ERROR, "uplink: not connected to the call");
                    }
                } else if (state != before) {
                    sendQuietly(channel, Protocol.STATUS,
                            state == UplinkRoute.State.CONNECTED ? "uplink: connected" : "uplink: lost the call");
                }
            }
            return route.state() == UplinkRoute.State.CONNECTED;
        }

        private void releaseTrack() {
            track.release();
            track = null;
            route.stopped();
        }

        /** Opens the uplink again after the phone dropped it; false until it's time, or if that fails. */
        private boolean reopen() {
            long now = SystemClock.elapsedRealtime();
            if (!recovery.shouldReopen(now)) {
                return false;
            }
            try {
                track = CallAudio.openUplink(bufferBytes);
                frames = 0;
                return true;
            } catch (Exception error) {
                recovery.reopenFailed(now);
                if (recovery.firstReport()) {
                    sendQuietly(channel, Protocol.STATUS, "uplink: reopen failed " + describe(error));
                }
                return false;
            }
        }

        synchronized void close() {
            closed = true;
            downlink.stop();
            if (track != null) {
                releaseTrack();
            }
            synchronized (micLock) {
                if (phoneMic != null && phoneMic.isMuted()) {
                    setPhoneMicMuted(false);
                }
            }
        }
    }

    private static void sendQuietly(Protocol.Channel channel, int type, String text) {
        try {
            channel.sendText(type, text);
        } catch (IOException macGone) {
            System.out.println("ERROR " + text);
        }
    }

    /** Captures the caller's voice and sends it to the Mac. */
    private static final class Downlink implements Runnable {
        private final Protocol.Channel channel;
        private volatile boolean running = true;
        private volatile AudioRecord record;
        private Thread thread;

        Downlink(Protocol.Channel channel) {
            this.channel = channel;
        }

        void start() {
            thread = new Thread(this, "downlink");
            thread.start();
        }

        @Override
        public void run() {
            try {
                record = CallAudio.openDownlink();
                record.startRecording();
                if (record.getRecordingState() != AudioRecord.RECORDSTATE_RECORDING) {
                    throw new IllegalStateException("capturing the call didn't start");
                }
                byte[] frame = new byte[Protocol.FRAME_BYTES];
                while (running) {
                    int read = record.read(frame, 0, frame.length);
                    if (read < 0) {
                        throw new IllegalStateException("capture stopped (" + read + ")");
                    }
                    if (read > 0) {
                        channel.send(Protocol.DOWNLINK, frame, read);
                    }
                }
            } catch (Exception error) {
                if (running) {
                    sendQuietly(channel, Protocol.ERROR, "downlink: " + describe(error));
                }
            } finally {
                AudioRecord current = record;
                if (current != null) {
                    current.release();
                }
            }
        }

        void stop() {
            running = false;
            AudioRecord current = record;
            if (current != null && current.getRecordingState() == AudioRecord.RECORDSTATE_RECORDING) {
                current.stop();
            }
            if (thread != null) {
                try {
                    thread.join(1000);
                } catch (InterruptedException ignored) {
                    Thread.currentThread().interrupt();
                }
            }
        }
    }
}
