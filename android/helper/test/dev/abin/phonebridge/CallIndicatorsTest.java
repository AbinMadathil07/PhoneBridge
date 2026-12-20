package dev.abin.phonebridge;

import static dev.abin.phonebridge.CallIndicators.ACTIVE;
import static dev.abin.phonebridge.CallIndicators.ALERTING;
import static dev.abin.phonebridge.CallIndicators.DIALING;
import static dev.abin.phonebridge.CallIndicators.HOLDING;
import static dev.abin.phonebridge.CallIndicators.IDLE;
import static dev.abin.phonebridge.CallIndicators.INCOMING;
import static dev.abin.phonebridge.CallIndicators.WAITING;

/** Runs with scripts/test-android-helper.sh, on the Mac's own JDK. */
public final class CallIndicatorsTest {
    private CallIndicatorsTest() {
    }

    public static void main(String[] args) {
        quietPhone();
        incomingCall();
        outgoingCallUntilAnswered();
        callWaiting();
        holdAndSwap();
        numbersMustBeDialable();
        System.out.println("CallIndicatorsTest: 6 passed");
    }

    private static void quietPhone() {
        expect(CallIndicators.describe(IDLE, IDLE, IDLE, null), "setup=none active=0 held=0");
    }

    private static void incomingCall() {
        expect(CallIndicators.describe(INCOMING, IDLE, IDLE, "+919812345678"),
                "setup=incoming active=0 held=0 number=+919812345678");
        expect(CallIndicators.describe(IDLE, ACTIVE, IDLE, "+919812345678"),
                "setup=none active=1 held=0 number=+919812345678");
    }

    private static void outgoingCallUntilAnswered() {
        expect(CallIndicators.describe(IDLE, DIALING, IDLE, null), "setup=outgoing active=0 held=0");
        expect(CallIndicators.describe(IDLE, ALERTING, IDLE, null), "setup=alerting active=0 held=0");
        expect(CallIndicators.describe(IDLE, ACTIVE, IDLE, null), "setup=none active=1 held=0");
    }

    private static void callWaiting() {
        expect(CallIndicators.describe(WAITING, ACTIVE, IDLE, "+917012345678"),
                "setup=incoming active=1 held=0 number=+917012345678");
    }

    private static void holdAndSwap() {
        expect(CallIndicators.describe(IDLE, IDLE, HOLDING, null), "setup=none active=1 held=2");
        expect(CallIndicators.describe(IDLE, ACTIVE, HOLDING, null), "setup=none active=1 held=1");
    }

    private static void numbersMustBeDialable() {
        check(CallIndicators.isDialable("*121#"), "service codes are fine");
        check(!CallIndicators.isDialable("98 12"), "spaces aren't sent");
        check(!CallIndicators.isDialable("12+3"), "a plus only leads");
        check(!CallIndicators.isDialable(""), "nothing isn't a number");
        expect(CallIndicators.describe(INCOMING, IDLE, IDLE, "Private"), "setup=incoming active=0 held=0");
        expect(CallIndicators.describe(INCOMING, IDLE, IDLE, "+91 98123-45678"),
                "setup=incoming active=0 held=0 number=+919812345678");
    }

    private static void expect(String actual, String expected) {
        check(actual.equals(expected), "expected \"" + expected + "\" but got \"" + actual + "\"");
    }

    private static void check(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }
}
