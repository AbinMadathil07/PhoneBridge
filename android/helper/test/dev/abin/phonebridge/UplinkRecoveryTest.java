package dev.abin.phonebridge;

/** Runs with scripts/test-android-helper.sh, on the Mac's own JDK. */
public final class UplinkRecoveryTest {
    private UplinkRecoveryTest() {
    }

    public static void main(String[] args) {
        reopensShortlyAfterADrop();
        waitsLongerAfterAFailedReopen();
        neverRetriesAPhoneThatCantTakeAudio();
        keepsReopeningAfterRepeatedDrops();
        reportsOnlyTheFirstProblem();
        System.out.println("UplinkRecoveryTest: 5 passed");
    }

    private static void reopensShortlyAfterADrop() {
        UplinkRecovery recovery = new UplinkRecovery();
        check(recovery.shouldReopen(0), "a working uplink may open right away");
        recovery.dropped(1_000);
        check(!recovery.shouldReopen(1_000 + UplinkRecovery.RETRY_MS - 1), "waits a moment after a drop");
        check(recovery.shouldReopen(1_000 + UplinkRecovery.RETRY_MS), "reopens once the wait is over");
    }

    private static void waitsLongerAfterAFailedReopen() {
        UplinkRecovery recovery = new UplinkRecovery();
        recovery.dropped(0);
        recovery.reopenFailed(UplinkRecovery.RETRY_MS);
        long next = UplinkRecovery.RETRY_MS + UplinkRecovery.RETRY_AFTER_FAILURE_MS;
        check(!recovery.shouldReopen(next - 1), "backs off after a failed reopen");
        check(recovery.shouldReopen(next), "tries again after backing off");
    }

    private static void neverRetriesAPhoneThatCantTakeAudio() {
        UplinkRecovery recovery = new UplinkRecovery();
        recovery.unsupported();
        check(!recovery.shouldReopen(Long.MAX_VALUE), "a phone without call redirection is left alone");
    }

    private static void keepsReopeningAfterRepeatedDrops() {
        UplinkRecovery recovery = new UplinkRecovery();
        long now = 0;
        for (int drop = 0; drop < 5; drop++) {
            recovery.dropped(now);
            now += UplinkRecovery.RETRY_MS;
            check(recovery.shouldReopen(now), "reopens after drop " + drop);
        }
    }

    private static void reportsOnlyTheFirstProblem() {
        UplinkRecovery recovery = new UplinkRecovery();
        check(recovery.firstReport(), "the first problem is reported");
        check(!recovery.firstReport(), "later ones are not");
    }

    private static void check(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }
}
