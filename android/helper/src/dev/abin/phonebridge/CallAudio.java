package dev.abin.phonebridge;

import android.media.AudioAttributes;
import android.media.AudioDeviceInfo;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.AudioTrack;
import android.media.MediaRecorder;

/**
 * The two halves of a cellular call's audio, as the shell user can reach them:
 * the downlink (what the caller says) through the VOICE_DOWNLINK capture
 * source, and the uplink (what the caller hears) through voice audio aimed at
 * the telephony device, which Android plays through its in-call music output.
 * The call-assistant usage that AudioManager#getCallUplinkInjectionAudioTrack
 * relies on shares an output with the phone's microphone; on a Galaxy S25 that
 * left it without a route, and the audio was silently thrown away. The shell user holds CALL_AUDIO_INTERCEPTION on Android 13 and later.
 */
final class CallAudio {
    private CallAudio() {
    }

    static AudioRecord openDownlink() throws Exception {
        AudioFormat format = new AudioFormat.Builder()
                .setSampleRate(Protocol.SAMPLE_RATE)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_IN_MONO)
                .build();
        int minimum = AudioRecord.getMinBufferSize(Protocol.SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT);
        AudioRecord record = new AudioRecord.Builder()
                .setContext(ShellRuntime.install())
                .setAudioSource(MediaRecorder.AudioSource.VOICE_DOWNLINK)
                .setAudioFormat(format)
                .setBufferSizeInBytes(Math.max(minimum, Protocol.FRAME_BYTES * 8))
                .build();
        if (record.getState() != AudioRecord.STATE_INITIALIZED) {
            record.release();
            throw new IllegalStateException("the call downlink can't be captured on this phone");
        }
        return record;
    }

    static AudioTrack openUplink(int bufferBytes) throws Exception {
        AudioDeviceInfo call = telephonyOutput();
        AudioAttributes attributes = new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
                .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH)
                .build();
        AudioFormat format = new AudioFormat.Builder()
                .setSampleRate(Protocol.SAMPLE_RATE)
                .setEncoding(AudioFormat.ENCODING_PCM_16BIT)
                .setChannelMask(AudioFormat.CHANNEL_OUT_MONO)
                .build();
        int minimum = AudioTrack.getMinBufferSize(Protocol.SAMPLE_RATE,
                AudioFormat.CHANNEL_OUT_MONO, AudioFormat.ENCODING_PCM_16BIT);
        AudioTrack track = new AudioTrack.Builder()
                .setContext(ShellRuntime.install())
                .setAudioAttributes(attributes)
                .setAudioFormat(format)
                .setBufferSizeInBytes(Math.max(minimum, bufferBytes))
                .setTransferMode(AudioTrack.MODE_STREAM)
                .build();
        if (track.getState() != AudioTrack.STATE_INITIALIZED) {
            track.release();
            throw new IllegalStateException("audio can't be played into calls on this phone");
        }
        // Set before playing, so nothing can come out of the phone's own speaker.
        if (!track.setPreferredDevice(call)) {
            track.release();
            throw new IllegalStateException("the phone refused to play audio into the call");
        }
        return track;
    }

    /** Whether a playing track really goes into the call. */
    static boolean isRoutedIntoCall(AudioTrack track) {
        AudioDeviceInfo device = track.getRoutedDevice();
        return device != null && device.getType() == AudioDeviceInfo.TYPE_TELEPHONY;
    }

    private static AudioDeviceInfo telephonyOutput() throws Exception {
        AudioManager audio = ShellRuntime.install().getSystemService(AudioManager.class);
        for (AudioDeviceInfo device : audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)) {
            if (device.getType() == AudioDeviceInfo.TYPE_TELEPHONY) {
                return device;
            }
        }
        throw new IllegalStateException("this phone has no output into calls");
    }
}
