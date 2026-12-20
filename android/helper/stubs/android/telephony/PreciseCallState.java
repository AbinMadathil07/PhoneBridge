package android.telephony;

/**
 * Compile-time stand-in for a system API missing from the public SDK. Only
 * the helper's build sees it; on the phone, Android's own class is used.
 */
public final class PreciseCallState {
    private PreciseCallState() {
    }

    public int getRingingCallState() {
        throw new UnsupportedOperationException("stub");
    }

    public int getForegroundCallState() {
        throw new UnsupportedOperationException("stub");
    }

    public int getBackgroundCallState() {
        throw new UnsupportedOperationException("stub");
    }
}
