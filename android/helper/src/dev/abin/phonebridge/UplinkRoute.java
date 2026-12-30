package dev.abin.phonebridge;

/**
 * Whether the uplink (the Mac's audio, played into the call) is really
 * connected to the call. A track can accept every write while the audio HAL
 * throws the audio away, so the route is checked, not assumed. Plain logic, so
 * it can be tested off the phone.
 */
final class UplinkRoute {
    /** How long a track may take to connect, or to come back after losing the call. */
    static final long CONNECT_MS = 5_000;
    static final long CHECK_MS = 100;

    enum State { CONNECTING, CONNECTED, FAILED }

    private State state = State.CONNECTING;
    private boolean started;
    private long connectingSince;
    private long nextCheck;

    /** A new track started playing; tracks have no route before that. */
    void started(long nowMs) {
        state = State.CONNECTING;
        started = true;
        connectingSince = nowMs;
        nextCheck = nowMs;
    }

    /** The track was released. */
    void stopped() {
        state = State.CONNECTING;
        started = false;
    }

    boolean checkDue(long nowMs) {
        return started && state != State.FAILED && nowMs >= nextCheck;
    }

    /** Takes in whether the track is routed into the call at {@code nowMs}. */
    State checked(boolean routed, long nowMs) {
        nextCheck = nowMs + CHECK_MS;
        if (routed) {
            state = State.CONNECTED;
        } else if (state == State.CONNECTED) {
            state = State.CONNECTING;
            connectingSince = nowMs;
        } else if (nowMs - connectingSince >= CONNECT_MS) {
            state = State.FAILED;
        }
        return state;
    }

    State state() {
        return state;
    }
}
