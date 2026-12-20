package com.fuck.compressor

/** Thin JNI wrapper over crates/fuck-android (Rust, links fuck-core). */
object Native {
    init {
        System.loadLibrary("fuck_core")
    }

    interface Progress {
        fun onProgress(done: Long, total: Long)
    }

    external fun nativeVersion(): String

    /** Open an archive, keep a lazy reader session, return JSON {format, items:[...]}. Throws on error. */
    external fun nativeOpen(path: String, password: String): String

    external fun nativeClose()

    /** Up to maxBytes of the entry's original bytes from the open session (null if missing). */
    external fun nativePreview(entry: String, maxBytes: Int): ByteArray?

    /** Compress inputs into out; returns JSON {raw,out,files,elapsed_ms,codec,encrypted}. Throws on error. */
    external fun nativeCompress(
        inputs: Array<String>,
        out: String,
        format: String,
        strategy: String,
        level: Int,
        password: String,
        progress: Progress?,
    ): String

    /** Extract the whole archive into outdir with progress; returns file count, or -1 when cancelled. Throws on error. */
    external fun nativeExtractProgress(archive: String, outdir: String, password: String, progress: Progress?): Int

    /** Ask the running nativeExtractProgress call to stop (thread-safe). */
    external fun nativeCancelExtract()
}
