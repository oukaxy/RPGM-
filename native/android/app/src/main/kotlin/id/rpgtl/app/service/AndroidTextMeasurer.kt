package id.rpgtl.app.service

import android.graphics.Paint
import android.graphics.Typeface
import uniffi.rpgtl_core.TextMeasurer

/**
 * UniFFI TextMeasurer backed by Android Paint.measureText with system font fallback.
 * Uses a bounded two-level cache (up to [maxFonts] paints, [maxEntries] text widths)
 * to avoid per-call Triple/Pair and Float boxing.
 */
class AndroidTextMeasurer(
    private val maxEntries: Int = 4_000,
    private val maxFonts: Int = 24,
) : TextMeasurer {
    private data class FontKey(val font: String, val sizeBits: Int)

    private class PaintBucket(
        val paint: Paint,
        val widths: LinkedHashMap<String, Float> = LinkedHashMap(128, 0.75f, true),
    )

    private val lock = Any()
    private var totalEntries = 0
    private val buckets = object : LinkedHashMap<FontKey, PaintBucket>(16, 0.75f, true) {
        override fun removeEldestEntry(
            eldest: MutableMap.MutableEntry<FontKey, PaintBucket>?,
        ): Boolean {
            if (size > maxFonts && eldest != null) {
                totalEntries -= eldest.value.widths.size
                return true
            }
            return false
        }
    }

    override fun measurePx(text: String, font: String, size: Float): Float {
        if (text.isEmpty()) return 0f
        val safeSize = size.coerceAtLeast(1f)
        val fontKey = FontKey(font, safeSize.toBits())
        synchronized(lock) {
            val bucket = buckets.getOrPut(fontKey) {
                PaintBucket(
                    Paint(Paint.ANTI_ALIAS_FLAG).apply {
                        typeface = Typeface.create(font.ifBlank { "sans-serif" }, Typeface.NORMAL)
                        textSize = safeSize
                    },
                )
            }
            bucket.widths[text]?.let { return it }
            val width = bucket.paint.measureText(text)
            bucket.widths[text] = width
            totalEntries += 1
            if (totalEntries > maxEntries) {
                evictOne(bucket)
            }
            return width
        }
    }

    private fun evictOne(active: PaintBucket) {
        val target = if (active.widths.size > 1) {
            active.widths
        } else {
            buckets.values.maxByOrNull { it.widths.size }?.widths ?: active.widths
        }
        val it = target.entries.iterator()
        if (it.hasNext()) {
            it.next()
            it.remove()
            totalEntries -= 1
        }
    }
}
