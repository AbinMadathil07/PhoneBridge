package dev.abin.phonebridge;

/**
 * When to reopen the uplink (the Mac's microphone, played into the call)
 * after the phone's audio system drops it mid-call, for instance when its
 * routing changes. Plain logic, so it can be tested off the phone.
 */
final class UplinkRecovery {
    /** Wait after a drop before reopening, and longer after a reopen fails. */
    static final long RETRY_MS = 300;
    static final long RETRY_AFTER_FAILURE_MS = 2_000;

    private boolean supported = true;
    private long retryAtMs;
    private boolean reported;

    /** The first open failed: this phone can't take audio into calls, so don't keep trying. */
    void unsupported() {
        supported = false;
    }

    /** A write failed and the track was released. */
    void dropped(long nowMs) {
        retryAtMs = nowMs + RETRY_MS;
    }

    void reopenFailed(long nowMs) {
        retryAtMs = nowMs + RETRY_AFTER_FAILURE_MS;
    }

    boolean shouldReopen(long nowMs) {
        return supported && nowMs >= retryAtMs;
    }

    /** True the first time only, so a struggling phone doesn't flood the Mac with messages. */
    boolean firstReport() {
        if (reported) {
            return false;
        }
        reported = true;
        return true;
    }
}
