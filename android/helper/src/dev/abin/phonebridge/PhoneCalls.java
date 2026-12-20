package dev.abin.phonebridge;

import android.telephony.PhoneStateListener;
import android.telephony.PreciseCallState;
import android.telephony.TelephonyManager;

import java.io.IOException;
import java.util.concurrent.Executor;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * Follows the phone's calls for the Mac, for when Bluetooth isn't there to
 * report them: precise call states, plus the other party's number. Sends a
 * PHONE frame whenever what the Mac would see changes.
 */
final class PhoneCalls {
    /** PhoneStateListener.LISTEN_PRECISE_CALL_STATE, a system API (needs READ_PRECISE_PHONE_STATE). */
    private static final int LISTEN_PRECISE_CALL_STATE = 0x00000800;

    /** Where reports go: the Mac, or the terminal for the "calls" diagnostic. */
    interface Reporter {
        void report(String text) throws IOException;
    }

    private final Reporter reporter;
    private final TelephonyManager telephony;
    // The listener runs on this one thread, so the fields below need no locks.
    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    private final Listener listener;
    private int ringing;
    private int foreground;
    private int background;
    private String number;
    private String sent;

    PhoneCalls(Reporter reporter) throws Exception {
        this.reporter = reporter;
        this.telephony = ShellRuntime.manager(TelephonyManager.class);
        this.listener = new Listener(executor);
    }

    void start() {
        telephony.listen(listener, PhoneStateListener.LISTEN_CALL_STATE | LISTEN_PRECISE_CALL_STATE);
    }

    void stop() {
        try {
            telephony.listen(listener, PhoneStateListener.LISTEN_NONE);
        } finally {
            executor.shutdownNow();
        }
    }

    private void report() {
        String text = CallIndicators.describe(ringing, foreground, background, number);
        if (text.equals(sent)) {
            return;
        }
        sent = text;
        try {
            reporter.report(text);
        } catch (IOException macGone) {
            // The Mac has gone; the server's read loop notices and ends the helper.
        }
    }

    private final class Listener extends PhoneStateListener {
        Listener(Executor executor) {
            super(executor);
        }

        /** Carries the other party's number, which precise call states don't. */
        @Override
        public void onCallStateChanged(int state, String phoneNumber) {
            if (state == TelephonyManager.CALL_STATE_IDLE) {
                number = null;
            } else if (phoneNumber != null && !phoneNumber.isEmpty()) {
                number = phoneNumber;
            }
            report();
        }

        /** A system API: Android calls it for LISTEN_PRECISE_CALL_STATE. */
        public void onPreciseCallStateChanged(PreciseCallState state) {
            ringing = state.getRingingCallState();
            foreground = state.getForegroundCallState();
            background = state.getBackgroundCallState();
            report();
        }
    }
}
