package pl.notatnik.core

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.pdf.PdfRenderer
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.os.ParcelFileDescriptor
import android.util.Base64
import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.RandomAccessFile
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
  private external fun parseFeedNative(base64: String, url: String, contentType: String): String
  private external fun extractArticleNative(base64: String, url: String, contentType: String): String
  private external fun feedArticleNative(feedJson: String, itemId: String): String
  private external fun mergeArticleNative(fallbackJson: String, extractedJson: String): String

  private fun runFeedCall(promise: Promise, fallback: String, call: () -> String) {
    mediaWorker.execute {
      try {
        promise.resolve(call())
      } catch (error: IllegalStateException) {
        promise.reject("ERR_FEED", error.message ?: fallback, null)
      } catch (_: Throwable) {
        promise.reject("ERR_FEED", fallback, null)
      }
    }
  }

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

    AsyncFunction("parseFeed") { base64: String, url: String, contentType: String, promise: Promise ->
      runFeedCall(promise, "Could not parse feed.") { parseFeedNative(base64, url, contentType) }
    }

    AsyncFunction("extractArticle") { base64: String, url: String, contentType: String, promise: Promise ->
      runFeedCall(promise, "Could not read article.") { extractArticleNative(base64, url, contentType) }
    }

    AsyncFunction("feedArticle") { feedJson: String, itemId: String, promise: Promise ->
      runFeedCall(promise, "Could not read article.") { feedArticleNative(feedJson, itemId) }
    }

    AsyncFunction("mergeArticle") { fallbackJson: String, extractedJson: String, promise: Promise ->
      runFeedCall(promise, "Could not read article.") { mergeArticleNative(fallbackJson, extractedJson) }
    }

    AsyncFunction("modelDirectory") { promise: Promise ->
      mediaWorker.execute {
        try {
          val context = requireNotNull(appContext.reactContext)
          // Expo FileSystem grants write access to new files under filesDir and cacheDir.
          val dir = File(context.filesDir, "notatnik-models")
          val previous = File(context.noBackupFilesDir, "notatnik-models")
          if (!dir.exists() && previous.isDirectory) previous.renameTo(dir)
          check(dir.isDirectory || dir.mkdirs())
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
          decodeFileToWav16kStreaming(inputFile, outputFile)
          promise.resolve(outputFile.absolutePath)
        } catch (err: Exception) {
          outputFile.delete()
          promise.reject("ERR_AUDIO", err.message ?: "Could not decode audio.", null)
        } finally {
          inputFile.delete()
        }
      }
    }

    AsyncFunction("compressAudioForSpeech") { inputPath: String, targetBitrate: Int, targetSampleRate: Int, promise: Promise ->
      mediaWorker.execute {
        val context = appContext.reactContext
        if (context == null) {
          promise.reject("ERR_AUDIO", "Missing Android context.", null)
          return@execute
        }
        val srcFile = File(inputPath)
        if (!srcFile.isFile) {
          promise.reject("ERR_AUDIO", "Input audio file not found.", null)
          return@execute
        }
        val cacheDir = File(context.cacheDir, "notatnik-stage").also { it.mkdirs() }
        val outFile = File(cacheDir, "speech-${UUID.randomUUID()}.m4a")
        try {
          val safeRate = targetSampleRate.coerceIn(12000, 24000)
          val safeBitrate = targetBitrate.coerceIn(12000, 48000)
          transcodeToSpeechM4a(srcFile, outFile, safeRate, safeBitrate)
          promise.resolve(outFile.absolutePath)
        } catch (err: Exception) {
          outFile.delete()
          promise.reject("ERR_AUDIO", err.message ?: "Could not compress audio.", null)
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

  /**
   * Stream-decodes any MediaExtractor-supported audio file directly to a 16 kHz mono PCM16 WAV
   * without buffering the full recording in JVM memory (handles multi-hour lectures safely).
   */
  private fun decodeFileToWav16kStreaming(inputFile: File, outputFile: File) {
    val headerPlaceholder = ByteArray(44)
    var totalOutSamples = 0L
    BufferedOutputStream(FileOutputStream(outputFile), 64 * 1024).use { bos ->
      bos.write(headerPlaceholder)
      streamResampledMonoPcm(inputFile, 16000) { pcmBytes, len ->
        bos.write(pcmBytes, 0, len)
        totalOutSamples += len / 2
      }
      bos.flush()
    }
    require(totalOutSamples > 0L) { "Empty audio stream." }
    val dataBytes = (totalOutSamples * 2L).coerceAtMost(Int.MAX_VALUE.toLong() - 36L).toInt()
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
    RandomAccessFile(outputFile, "rw").use { raf ->
      raf.seek(0)
      raf.write(header.array())
    }
  }

  private fun streamResampledMonoPcm(
    file: File,
    dstRate: Int,
    onChunk: (ByteArray, Int) -> Unit,
  ) {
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
      var sampleRate = if (format.containsKey(MediaFormat.KEY_SAMPLE_RATE)) format.getInteger(MediaFormat.KEY_SAMPLE_RATE) else dstRate
      var channels = if (format.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) format.getInteger(MediaFormat.KEY_CHANNEL_COUNT) else 1

      val codec = MediaCodec.createDecoderByType(mime)
      try {
        codec.configure(format, null, null, 0)
        codec.start()
        val info = MediaCodec.BufferInfo()
        var inputDone = false
        var outputDone = false
        var fracPos = 0.0
        var prevSample = 0.0
        var hasPrev = false
        var outScratch = ByteArray(16 * 1024)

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
                sampleRate = max(8000, outFmt.getInteger(MediaFormat.KEY_SAMPLE_RATE))
              }
              if (outFmt.containsKey(MediaFormat.KEY_CHANNEL_COUNT)) {
                channels = max(1, outFmt.getInteger(MediaFormat.KEY_CHANNEL_COUNT))
              }
            }
            outIdx >= 0 -> {
              val outBuf = codec.getOutputBuffer(outIdx)
              if (outBuf != null && info.size > 0) {
                outBuf.position(info.offset)
                outBuf.limit(info.offset + info.size)
                val raw = ByteArray(info.size)
                outBuf.get(raw)
                val ch = max(1, channels)
                val frames = raw.size / (2 * ch)
                if (frames > 0) {
                  val bb = ByteBuffer.wrap(raw).order(ByteOrder.LITTLE_ENDIAN)
                  val mono = ShortArray(frames)
                  for (i in 0 until frames) {
                    var sum = 0
                    for (c in 0 until ch) sum += bb.short.toInt()
                    mono[i] = (sum / ch).toShort()
                  }
                  if (sampleRate == dstRate) {
                    val needed = frames * 2
                    if (outScratch.size < needed) outScratch = ByteArray(needed)
                    val outBb = ByteBuffer.wrap(outScratch, 0, needed).order(ByteOrder.LITTLE_ENDIAN)
                    for (s in mono) outBb.putShort(s)
                    onChunk(outScratch, needed)
                  } else {
                    val step = sampleRate.toDouble() / dstRate.toDouble()
                    if (!hasPrev) {
                      prevSample = mono[0].toDouble()
                      hasPrev = true
                    }
                    val estOut = ((frames / step) + 8).toInt() * 2
                    if (outScratch.size < estOut) outScratch = ByteArray(estOut)
                    var written = 0
                    val limit = frames.toDouble()
                    while (fracPos < limit) {
                      val idx = kotlin.math.floor(fracPos).toInt().coerceIn(0, frames - 1)
                      val frac = fracPos - idx
                      val s0 = if (idx < 0) prevSample else mono[idx].toDouble()
                      val s1 = if (idx + 1 < frames) mono[idx + 1].toDouble() else mono[frames - 1].toDouble()
                      val v = (s0 + (s1 - s0) * frac).roundToInt().coerceIn(Short.MIN_VALUE.toInt(), Short.MAX_VALUE.toInt()).toShort()
                      if (written + 2 > outScratch.size) {
                        outScratch = outScratch.copyOf(outScratch.size * 2)
                      }
                      outScratch[written] = (v.toInt() and 0xff).toByte()
                      outScratch[written + 1] = ((v.toInt() ushr 8) and 0xff).toByte()
                      written += 2
                      fracPos += step
                    }
                    fracPos -= limit
                    prevSample = mono[frames - 1].toDouble()
                    if (written > 0) onChunk(outScratch, written)
                  }
                }
              }
              codec.releaseOutputBuffer(outIdx, false)
              if (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM != 0) {
                outputDone = true
              }
            }
          }
        }
      } finally {
        try { codec.stop() } catch (_: Exception) {}
        codec.release()
      }
    } finally {
      extractor.release()
    }
  }

  private fun transcodeToSpeechM4a(inputFile: File, outputFile: File, sampleRate: Int, bitrate: Int) {
    val encFormat = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, sampleRate, 1).apply {
      setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
      setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
      setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 16384)
    }
    val encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC)
    val muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
    var muxerTrack = -1
    var muxerStarted = false
    val outInfo = MediaCodec.BufferInfo()
    var ptsSamples = 0L

    fun drainEncoder(endOfStream: Boolean) {
      var idleSpins = 0
      while (true) {
        val outIdx = encoder.dequeueOutputBuffer(outInfo, if (endOfStream) 10_000 else 0)
        when {
          outIdx == MediaCodec.INFO_TRY_AGAIN_LATER -> {
            if (!endOfStream || ++idleSpins > 200) break
          }
          outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
            idleSpins = 0
            if (!muxerStarted) {
              muxerTrack = muxer.addTrack(encoder.outputFormat)
              muxer.start()
              muxerStarted = true
            }
          }
          outIdx >= 0 -> {
            idleSpins = 0
            val encodedBuf = encoder.getOutputBuffer(outIdx)
            if (encodedBuf != null && outInfo.size > 0 && muxerStarted &&
                (outInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0) {
              encodedBuf.position(outInfo.offset)
              encodedBuf.limit(outInfo.offset + outInfo.size)
              muxer.writeSampleData(muxerTrack, encodedBuf, outInfo)
            }
            encoder.releaseOutputBuffer(outIdx, false)
            if ((outInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) break
          }
        }
      }
    }

    try {
      encoder.configure(encFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
      encoder.start()
      streamResampledMonoPcm(inputFile, sampleRate) { pcmBytes, len ->
        var offset = 0
        while (offset < len) {
          val inIdx = encoder.dequeueInputBuffer(10_000)
          if (inIdx >= 0) {
            val inBuf = encoder.getInputBuffer(inIdx)!!
            inBuf.clear()
            val take = min(len - offset, inBuf.capacity())
            inBuf.put(pcmBytes, offset, take)
            val ptsUs = (ptsSamples * 1_000_000L) / sampleRate
            encoder.queueInputBuffer(inIdx, 0, take, ptsUs, 0)
            ptsSamples += take / 2
            offset += take
          }
          drainEncoder(false)
        }
      }
      var eosSent = false
      for (attempt in 0 until 50) {
        val eosIdx = encoder.dequeueInputBuffer(10_000)
        if (eosIdx >= 0) {
          val ptsUs = (ptsSamples * 1_000_000L) / sampleRate
          encoder.queueInputBuffer(eosIdx, 0, 0, ptsUs, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
          eosSent = true
          break
        }
        drainEncoder(false)
      }
      if (eosSent) drainEncoder(true)
    } finally {
      try { encoder.stop() } catch (_: Exception) {}
      encoder.release()
      try { if (muxerStarted) muxer.stop() } catch (_: Exception) {}
      muxer.release()
    }
  }
}
