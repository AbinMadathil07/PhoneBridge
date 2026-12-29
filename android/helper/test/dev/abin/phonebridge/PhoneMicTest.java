package dev.abin.phonebridge;

/** Runs with scripts/test-android-helper.sh, on the Mac's own JDK. */
public final class PhoneMicTest {
    private PhoneMicTest() {
    }

    public static void main(String[] args) {
        leavesTheMicAloneUntilTheMacIsHeard();
        mutesOnceTheMacIsHeard();
        setsTheMuteAgainPeriodically();
        givesTheMicBackWhenTheMacGoesQuiet();
        mutesAgainWhenTheMacReturns();
        asksForQualcommsUplinkDeviceMute();
        asksForSamsungsOwnMute();
        System.out.println("PhoneMicTest: 7 passed");
    }

    private static void leavesTheMicAloneUntilTheMacIsHeard() {
        PhoneMic mic = new PhoneMic();
        check(mic.next(0) == PhoneMic.Step.NONE, "nothing happens before the Mac's audio arrives");
        check(mic.next(60_000) == PhoneMic.Step.NONE, "nor later, if it never does");
        check(!mic.isMuted(), "the phone's mic stays on");
    }

    private static void mutesOnceTheMacIsHeard() {
        PhoneMic mic = new PhoneMic();
        mic.heardMac(1_000);
        check(mic.next(1_000) == PhoneMic.Step.MUTE, "mutes as soon as the Mac is heard");
        check(mic.isMuted(), "and says so");
        mic.heardMac(1_100);
        check(mic.next(1_100) == PhoneMic.Step.NONE, "doesn't repeat itself right away");
    }

    private static void setsTheMuteAgainPeriodically() {
        PhoneMic mic = new PhoneMic();
        mic.heardMac(0);
        mic.next(0);
        mic.heardMac(PhoneMic.REFRESH_MS - 1);
        check(mic.next(PhoneMic.REFRESH_MS - 1) == PhoneMic.Step.NONE, "waits for the refresh");
        mic.heardMac(PhoneMic.REFRESH_MS);
        check(mic.next(PhoneMic.REFRESH_MS) == PhoneMic.Step.MUTE, "sets the mute again");
    }

    private static void givesTheMicBackWhenTheMacGoesQuiet() {
        PhoneMic mic = new PhoneMic();
        mic.heardMac(0);
        mic.next(0);
        check(mic.next(PhoneMic.MAC_QUIET_MS - 1) == PhoneMic.Step.NONE, "a short pause is fine");
        check(mic.next(PhoneMic.MAC_QUIET_MS) == PhoneMic.Step.UNMUTE, "a longer one gives the mic back");
        check(!mic.isMuted(), "and says so");
        check(mic.next(PhoneMic.MAC_QUIET_MS + 10_000) == PhoneMic.Step.NONE, "only once");
    }

    private static void mutesAgainWhenTheMacReturns() {
        PhoneMic mic = new PhoneMic();
        mic.heardMac(0);
        mic.next(0);
        mic.next(PhoneMic.MAC_QUIET_MS);
        mic.heardMac(10_000);
        check(mic.next(10_000) == PhoneMic.Step.MUTE, "the Mac is back, so the phone's mic goes again");
    }

    private static void asksForQualcommsUplinkDeviceMute() {
        check(PhoneMic.parameters(true, "Google").equals("device_mute=true;direction=tx"), "mute");
        check(PhoneMic.parameters(false, "Google").equals("device_mute=false;direction=tx"), "unmute");
    }

    private static void asksForSamsungsOwnMute() {
        check(PhoneMic.parameters(true, "samsung").equals("l_voice_tx_control_mode=1"), "mute");
        check(PhoneMic.parameters(false, "samsung").equals("l_voice_tx_control_mode=0"), "unmute");
    }

    private static void check(boolean condition, String what) {
        if (!condition) {
            throw new AssertionError(what);
        }
    }
}
