package pl.notatnik.core

import expo.modules.kotlin.Promise
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import java.io.File
import java.util.concurrent.Executors

class NotatnikCoreModule : Module() {
  companion object {
    private val worker = Executors.newSingleThreadExecutor()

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
  }
}
