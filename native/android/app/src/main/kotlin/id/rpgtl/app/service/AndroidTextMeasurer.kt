package id.rpgtl.app.service

import android.graphics.Paint
import android.graphics.Typeface
import uniffi.rpgtl_core.TextMeasurer

/**
 * UniFFI TextMeasurer backed by Android Paint.measureText with system font fallback.
 * Uses a bounded 4,000-entry LRU cache keyed by (font, size, text).
 */
class AndroidTextMeasurer(
    private val maxEntries: Int = 4_000,
) : TextMeasurer {
    private val lock = Any()
    private val paints = HashMap<Pair<String, Float>, Paint>()
    private val cache = object : LinkedHashMap<Triple<String, Float, String>, Float>(256, 0.75f, true) {
        override fun removeEldestEntry(
            eldest: MutableMap.MutableEntry<Triple<String, Float, String>, Float>?,
        ): Boolean = size > maxEntries
    }

    override fun measurePx(text: String, font: String, size: Float): Float {
        if (text.isEmpty()) return 0f
        val key = Triple(font, size, text)
        synchronized(lock) {
            cache[key]?.let { return it }
            val paint = paints.getOrPut(font to size) {
                Paint(Paint.ANTI_ALIAS_FLAG).apply {
                    typeface = Typeface.create(font.ifBlank { "sans-serif" }, Typeface.NORMAL)
                    textSize = size.coerceAtLeast(1f)
                }
            }
            val width = paint.measureText(text)
            cache[key] = width
            return width
        }
    }
}
