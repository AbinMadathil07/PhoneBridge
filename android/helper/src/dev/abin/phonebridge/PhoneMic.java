package dev.abin.phonebridge;

/**
 * Keeps the phone's own microphone out of a call while the Mac's audio is
 * going into it, so the caller hears only the Mac.
 *
 * Android's microphone mute can't do this: Telecom follows it and mutes the
 * call itself at the modem, the Mac's audio included. Qualcomm's audio HAL
 * takes a "device mute" for the call's uplink instead, which mutes only the
 * microphone. Samsung's ignores that and has a control of its own. Phones with
 * neither ignore the request, and their microphone stays on.
 *
 * The mute lasts only while the Mac's audio keeps arriving. If the Mac goes
 * quiet (asleep, out of reach), the call gets the phone's microphone back.
 */
final class PhoneMic {
    /** How long the Mac's audio may pause before the phone's microphone comes back. */
    static final long MAC_QUIET_MS = 1_500;
    /** A call can switch microphones (speaker, a headset), so the mute is set again this often. */
    static final long REFRESH_MS = 2_000;

    enum Step { NONE, MUTE, UNMUTE }

    private boolean muted;
    private boolean heardMac;
    private long lastMacAudio;
    private long nextRefresh;

    /** The Mac's audio went into the call at {@code now}. */
    synchronized void heardMac(long now) {
        heardMac = true;
        lastMacAudio = now;
    }

    /** What the phone's microphone needs at {@code now}. */
    synchronized Step next(long now) {
        boolean macLive = heardMac && now - lastMacAudio < MAC_QUIET_MS;
        if (macLive && (!muted || now >= nextRefresh)) {
            muted = true;
            nextRefresh = now + REFRESH_MS;
            return Step.MUTE;
        }
        if (!macLive && muted) {
            muted = false;
            return Step.UNMUTE;
        }
        return Step.NONE;
    }

    synchronized boolean isMuted() {
        return muted;
    }

    /** The audio HAL parameters for muting or unmuting the call's microphone. */
    static String parameters(boolean muted, String manufacturer) {
        if (manufacturer.equalsIgnoreCase("samsung")) {
            return "l_voice_tx_control_mode=" + (muted ? 1 : 0);
        }
        return "device_mute=" + muted + ";direction=tx";
    }

    static void apply(boolean muted) throws Exception {
        String manufacturer = (String) Class.forName("android.os.Build").getField("MANUFACTURER").get(null);
        Object status = Class.forName("android.media.AudioSystem")
                .getMethod("setParameters", String.class)
                .invoke(null, parameters(muted, manufacturer));
        if (!Integer.valueOf(0).equals(status)) {
            throw new IllegalStateException("the phone refused (" + status + ")");
        }
    }
}
