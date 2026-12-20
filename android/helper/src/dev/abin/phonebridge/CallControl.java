package dev.abin.phonebridge;

import android.net.Uri;
import android.os.Bundle;
import android.telecom.TelecomManager;

/**
 * Places, answers and ends calls for the Mac when Bluetooth isn't connected,
 * through the phone's own call manager. adb's shell user holds CALL_PHONE
 * and ANSWER_PHONE_CALLS, so nothing needs installing.
 */
final class CallControl {
    private CallControl() {
    }

    /** Runs "dial NUMBER", "answer" or "end"; throws when the phone refuses. */
    static void run(String command) throws Exception {
        TelecomManager telecom = ShellRuntime.manager(TelecomManager.class);
        if (command.startsWith("dial ")) {
            String number = command.substring("dial ".length()).trim();
            if (!CallIndicators.isDialable(number)) {
                throw new IllegalArgumentException("not a number the phone can dial");
            }
            telecom.placeCall(Uri.fromParts("tel", number, null), new Bundle());
        } else if (command.equals("answer")) {
            telecom.acceptRingingCall();
        } else if (command.equals("end")) {
            if (!telecom.endCall()) {
                throw new IllegalStateException("there was no call to end");
            }
        } else {
            throw new IllegalArgumentException("unknown command");
        }
    }
}
