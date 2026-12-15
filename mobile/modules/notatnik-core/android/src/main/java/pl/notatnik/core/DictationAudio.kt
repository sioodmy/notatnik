package pl.notatnik.core

import android.annotation.SuppressLint
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import android.util.Base64
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Keeps microphone PCM in memory for the local speech recognizer. */
internal class DictationAudio {
  private var active: Capture? = null

  @Synchronized
  @SuppressLint("MissingPermission")
  fun start(id: String) {
    check(active == null) { "Dictation is already running." }
    val minimum = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
    check(minimum > 0) { "The microphone does not support 16 kHz PCM." }
    val recorder = AudioRecord(
      MediaRecorder.AudioSource.VOICE_RECOGNITION,
      RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(minimum, 4096),
    )
    try {
      check(recorder.state == AudioRecord.STATE_INITIALIZED)
      recorder.startRecording()
      check(recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING)
      active = Capture(id, recorder)
    } catch (error: Exception) {
      recorder.release()
      throw error
    }
  }

  @Synchronized
  fun read(id: String, finish: Boolean): String {
    val capture = active?.takeIf { it.id == id } ?: return ""
    if (finish) {
      active = null
      capture.close()
    }
    return capture.read()
  }

  @Synchronized
  fun cancel(id: String?) {
    val capture = active?.takeIf { id == null || it.id == id } ?: return
    active = null
    capture.close()
  }

  private class Capture(val id: String, private val recorder: AudioRecord) {
    private val pending = ByteArrayOutputStream()
    @Volatile private var running = true
    @Volatile private var error: Exception? = null

    private val thread = Thread({
      val samples = ShortArray(1024)
      val bytes = ByteBuffer.allocate(samples.size * 2).order(ByteOrder.LITTLE_ENDIAN)
      try {
        while (running) {
          val count = recorder.read(samples, 0, samples.size, AudioRecord.READ_BLOCKING)
          if (count < 0 && !running) break
          check(count >= 0) { "Lost access to the microphone." }
          bytes.clear()
          for (i in 0 until count) bytes.putShort(samples[i])
          synchronized(pending) {
            check(pending.size() + bytes.position() <= RATE * 2 * 60) { "Dictation audio buffer overflowed." }
            pending.write(bytes.array(), 0, bytes.position())
          }
        }
      } catch (failure: Exception) {
        if (running) error = failure
      }
    }, "notatnik-dictation").apply { start() }

    fun read(): String {
      error?.let { throw it }
      val data = synchronized(pending) { pending.toByteArray().also { pending.reset() } }
      return Base64.encodeToString(data, Base64.NO_WRAP)
    }

    fun close() {
      running = false
      try {
        if (recorder.recordingState == AudioRecord.RECORDSTATE_RECORDING) recorder.stop()
        thread.join()
      } finally {
        recorder.release()
      }
    }
  }

  private companion object {
    const val RATE = 16000
  }
}
