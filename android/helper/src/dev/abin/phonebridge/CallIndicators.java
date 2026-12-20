package dev.abin.phonebridge;

/**
 * Turns Android's precise call states into the indicators a Bluetooth
 * hands-free link reports (call set-up, a call in progress, calls on hold),
 * so the Mac can follow calls the same way with or without Bluetooth.
 * Plain logic, so it can be tested off the phone.
 */
final class CallIndicators {
    // android.telephony.PreciseCallState values.
    static final int IDLE = 0;
    static final int ACTIVE = 1;
    static final int HOLDING = 2;
    static final int DIALING = 3;
    static final int ALERTING = 4;
    static final int INCOMING = 5;
    static final int WAITING = 6;

    private CallIndicators() {
    }

    /**
     * "setup=incoming active=0 held=0", plus " number=…" when it's known.
     * Held follows Bluetooth: 1 is a call held with another active, 2 is held
     * with none active.
     */
    static String describe(int ringing, int foreground, int background, String number) {
        String setup;
        if (ringing == INCOMING || ringing == WAITING) {
            setup = "incoming";
        } else if (foreground == DIALING) {
            setup = "outgoing";
        } else if (foreground == ALERTING) {
            setup = "alerting";
        } else {
            setup = "none";
        }
        boolean held = background == HOLDING;
        boolean active = foreground == ACTIVE || held;
        int heldState = !held ? 0 : foreground == ACTIVE ? 1 : 2;
        StringBuilder text = new StringBuilder()
                .append("setup=").append(setup)
                .append(" active=").append(active ? 1 : 0)
                .append(" held=").append(heldState);
        String dialable = number == null ? "" : number.replaceAll("[\\s().-]", "");
        if (isDialable(dialable)) {
            text.append(" number=").append(dialable);
        }
        return text.toString();
    }

    /** Digits, '*', '#' and a leading '+': what the Mac may show and dial. */
    static boolean isDialable(String number) {
        if (number.isEmpty() || number.length() > 32) {
            return false;
        }
        for (int i = 0; i < number.length(); i++) {
            char c = number.charAt(i);
            boolean digit = c >= '0' && c <= '9';
            if (!digit && c != '*' && c != '#' && !(c == '+' && i == 0)) {
                return false;
            }
        }
        return true;
    }
}
