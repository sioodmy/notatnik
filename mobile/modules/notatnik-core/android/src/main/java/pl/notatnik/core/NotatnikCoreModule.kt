package pl.notatnik.core

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.os.ParcelFileDescriptor
import android.util.Base64
import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.Executors
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

class NotatnikCoreModule : Module() {
  companion object {
    private val worker = Executors.newSingleThreadExecutor()
    private val mediaWorker = Executors.newSingleThreadExecutor()

    init {
      System.loadLibrary("notatnik_mobile")
    }
  }

  private external fun executeNative(directory: String, command: String): String

  override fun definition() = ModuleDefinition {
    Name("NotatnikCore")

    AsyncFunction("execute") { command: String, promise: Promise ->
      worker.execute {
        val directory = try {
          val root = requireNotNull(appContext.reactContext?.noBackupFilesDir)
          File(root, "notatnik").also { check(it.isDirectory || it.mkdirs()) }
        } catch (_: Exception) {
          promise.reject("ERR_STORAGE", "Could not open notebook storage.", null)
          return@execute
        }

        try {
          promise.resolve(executeNative(directory.absolutePath, command))
        } catch (error: IllegalStateException) {
          promise.reject("ERR_NOTATNIK", error.message, null)
        } catch (_: Exception) {
          promise.reject("ERR_NOTATNIK", "Could not run the notebook command.", null)
        }
      }
    }

    AsyncFunction("modelDirectory") { promise: Promise ->
      mediaWorker.execute {
        try {
          val root = requireNotNull(appContext.reactContext?.noBackupFilesDir)
          val dir = File(root, "notatnik-models").also { check(it.isDirectory || it.mkdirs()) }
          promise.resolve(dir.absolutePath)
        } catch (_: Exception) {
          promise.reject("ERR_STORAGE", "Could not open local model directory.", null)
        }
      }
    }

    AsyncFunction("renderPdfPage") { base64Pdf: String, pageIndex: Int, widthPx: Int, promise: Promise ->
      mediaWorker.execute {
        try {
          val context = requireNotNull(appContext.reactContext)
          val cacheDir = File(context.cacheDir, "notatnik-pdf-render").also { it.mkdirs() }
          val pdfFile = stagePdfCached(cacheDir, base64Pdf)
          ParcelFileDescriptor.open(pdfFile, ParcelFileDescriptor.MODE_READ_ONLY).use { pfd ->
            PdfRenderer(pfd).use { renderer ->
              val count = max(1, renderer.pageCount)
              val clampedIdx = min(max(0, pageIndex), count - 1)
              renderer.openPage(clampedIdx).use { page ->
                val targetW = min(max(120, widthPx), 2200)
                val aspect = if (page.width > 0) page.height.toFloat() / page.width.toFloat() else 1.414f
                val targetH = min(max(120, (targetW * aspect).roundToInt()), 3200)
                val bitmap = Bitmap.createBitmap(targetW, targetH, Bitmap.Config.ARGB_8888)
                try {
                  val canvas = Canvas(bitmap)
                  canvas.drawColor(Color.WHITE)
                  page.render(bitmap, null, null, PdfRenderer.Page.RENDER_MODE_FOR_DISPLAY)
                  val out = ByteArrayOutputStream()
                  val quality = if (targetW <= 240) 74 else 88
                  bitmap.compress(Bitmap.CompressFormat.JPEG, quality, out)
                  val b64 = Base64.encodeToString(out.toByteArray(), Base64.NO_WRAP)
                  promise.resolve(
                    mapOf(
                      "data" to b64,
                      "width" to targetW,
                      "height" to targetH,
                      "pageCount" to count,
                    )
                  )
                } finally {
                  bitmap.recycle()
                }
              }
            }
          }
        } catch (err: Exception) {
          promise.reject("ERR_PDF", err.message ?: "Could not render PDF page.", null)
        }
      }
    }

    AsyncFunction("decodeAudioToWav16k") { base64Audio: String, mime: String, promise: Promise ->
      mediaWorker.execute {
        val context = appContext.reactContext
        if (context == null) {
          promise.reject("ERR_AUDIO", "Missing Android context.", null)
          return@execute
        }
        val cacheDir = File(context.cacheDir, "notatnik-whisper").also { it.mkdirs() }
        val ext = when {
          mime.contains("mpeg") || mime.contains("mp3") -> "mp3"
          mime.contains("wav") -> "wav"
          mime.contains("ogg") -> "ogg"
          mime.contains("webm") -> "webm"
          mime.contains("aac") -> "aac"
          else -> "m4a"
        }
        val inputFile = File(cacheDir, "in-${UUID.randomUUID()}.$ext")
        val outputFile = File(cacheDir, "pcm16k-${UUID.randomUUID()}.wav")
        try {
          inputFile.writeBytes(Base64.decode(base64Audio, Base64.DEFAULT))
          val (monoSamples, srcRate) = decodeFileToMonoPcm16(inputFile)
          val resampled = resamplePcm16To16k(monoSamples, srcRate)
          writeWav16kMono(outputFile, resampled)
          promise.resolve(outputFile.absolutePath)
        } catch (err: Exception) {
          outputFile.delete()
          promise.reject("ERR_AUDIO", err.message ?: "Could not decode audio.", null)
        } finally {
          inputFile.delete()
        }
      }
    }
  }

  private fun stagePdfCached(dir: File, base64Pdf: String): File {
    val digest = MessageDigest.getInstance("SHA-256")
    val sample = if (base64Pdf.length > 4096) {
      base64Pdf.substring(0, 2048) + base64Pdf.length + base64Pdf.substring(base64Pdf.length - 2048)
    } else {
      base64Pdf
    }
    val hash = digest.digest(sample.toByteArray()).joinToString("") { "%02x".format(it) }.take(24)
    val file = File(dir, "$hash.pdf")
    if (file.isFile && file.length() > 0) {
      file.setLastModified(System.currentTimeMillis())
      return file
    }
    val bytes = Base64.decode(base64Pdf, Base64.DEFAULT)
    file.writeBytes(bytes)
    // Keep cache compact (max 3 PDFs)
    dir.listFiles()?.sortedByDescending { it.lastModified() }?.drop(3)?.forEach { it.delete() }
    return file
  }

  private fun decodeFileToMonoPcm16(file: File): Pair<ShortArray, Int> {
    val extractor = MediaExtractor()
    try {
      extractor.setDataSource(file.absolutePath)
      var trackIdx = -1
      var format: MediaFormat? = null
      for (i in 0 until extractor.trackCount) {
        val f = extractor.getTrackFormat(i)
        val mime = f.getString(MediaFormat.KEY_MIME) ?: continue
        if (mime.startsWith("audio/")) {
          trackIdx = i
          format = f
          break
        }
      }
      require(trackIdx >= 0 && format != null) { "No audio track found." }
      extractor.selectTrack(trackIdx)
      val mime = format.getString(MediaFormat.KEY_MIME)!!
      var sampleRate = if (format.containsKey(MediaFormat.KEY_SAMPLE_RATE)) format.getInteger(MediaFormat.KEY_SAMPLE_RATE) else 16000
      var channels = if (format.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) format.getInteger(MediaFormat.KEY_CHANNEL_COUNT) else 1

      val codec = MediaCodec.createDecoderByType(mime)
      try {
        codec.configure(format, null, null, 0)
        codec.start()
        val info = MediaCodec.BufferInfo()
        val out = ByteArrayOutputStream(64 * 1024)
        var inputDone = false
        var outputDone = false
        while (!outputDone) {
          if (!inputDone) {
            val inIdx = codec.dequeueInputBuffer(10_000)
            if (inIdx >= 0) {
              val inBuf = codec.getInputBuffer(inIdx)!!
              val size = extractor.readSampleData(inBuf, 0)
              if (size < 0) {
                codec.queueInputBuffer(inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                inputDone = true
              } else {
                codec.queueInputBuffer(inIdx, 0, size, extractor.sampleTime, 0)
                extractor.advance()
              }
            }
          }
          val outIdx = codec.dequeueOutputBuffer(info, 10_000)
          when {
            outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
              val outFmt = codec.outputFormat
              if (outFmt.containsKey(MediaFormat.KEY_SAMPLE_RATE)) {
                sampleRate = outFmt.getInteger(MediaFormat.KEY_SAMPLE_RATE)
              }
              if (outFmt.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) {
                channels = outFmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT)
              }
            }
            outIdx >= 0 -> {
              val outBuf = codec.getOutputBuffer(outIdx)
              if (outBuf != null && info.size > 0) {
                outBuf.position(info.offset)
                outBuf.limit(info.offset + info.size)
                val chunk = ByteArray(info.size)
                outBuf.get(chunk)
                out.write(chunk)
              }
              codec.releaseOutputBuffer(outIdx, false)
              if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                outputDone = true
              }
            }
          }
        }
        val raw = out.toByteArray()
        val ch = max(1, channels)
        val totalFrames = raw.size / (2 * ch)
        val bb = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN)
        val mono = ShortArray(totalFrames)
        for (i in 0 until totalFrames) {
          var sum = 0
          for (c in 0 until ch) {
            sum += bb.short.toInt()
          }
          mono[i] = (sum / ch).toShort()
        }
        return Pair(mono, max(8000, sampleRate))
      } finally {
        try { codec.stop() } catch (_: Exception) {}
        codec.release()
      }
    } finally {
      extractor.release()
    }
  }

  private fun resamplePcm16To16k(mono: ShortArray, srcRate: Int): ShortArray {
    if (mono.isEmpty() || srcRate == 16000) return mono
    val ratio = srcRate.toDouble() / 16000.0
    val outLen = max(1, (mono.size / ratio).roundToInt())
    val out = ShortArray(outLen)
    for (i in 0 until outLen) {
      val pos = i * ratio
      val idx = min(pos.toInt(), mono.size - 1)
      val next = min(idx + 1, mono.size - 1)
      val frac = pos - idx
      val v = mono[idx] + (mono[next] - mono[idx]) * frac
      out[i] = v.roundToInt().coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort()
    }
    return out
  }

  private fun writeWav16kMono(file: File, samples: ShortArray) {
    val dataBytes = samples.size * 2
    val header = ByteBuffer.allocate(44).order(ByteOrder.LITTLE_ENDIAN)
    header.put("RIFF".toByteArray(Charsets.US_ASCII))
    header.putInt(36 + dataBytes)
    header.put("WAVEfmt ".toByteArray(Charsets.US_ASCII))
    header.putInt(16)
    header.putShort(1) // PCM
    header.putShort(1) // mono
    header.putInt(16000)
    header.putInt(32000)
    header.putShort(2)
    header.putShort(16)
    header.put("data".toByteArray(Charsets.US_ASCII))
    header.putInt(dataBytes)

    val pcm = ByteBuffer.allocate(dataBytes).order(ByteOrder.LITTLE_ENDIAN)
    for (s in samples) pcm.putShort(s)
    FileOutputStream(file).use { fos ->
      fos.write(header.array())
      fos.write(pcm.array())
    }
  }
}
