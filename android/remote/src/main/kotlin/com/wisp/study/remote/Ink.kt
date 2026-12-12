package com.wisp.study.remote

/** Coverage of black ink on the displayed sheet. Only these bytes are saved or sent. */
class Ink(val width: Int, val height: Int, val mask: ByteArray) {
    init {
        require(width in 1..640 && height in 1..360 && mask.size == width * height && mask.any { it.toInt() != 0 })
    }

    fun pixels() = IntArray(mask.size) { mask[it].toInt() shl 24 }

    companion object {
        /** Estimate the paper locally using a summed area table, to tolerate uneven lighting. */
        fun extract(w: Int, h: Int, pixels: IntArray): Ink? {
            require(w in 1..640 && h in 1..360 && w*h == pixels.size)
            val stride = w + 1
            val sum = IntArray(stride * (h+1))
            val gray = IntArray(w*h) { i ->
                val c = pixels[i]
                ((c shr 16 and 255)*30 + (c shr 8 and 255)*59 + (c and 255)*11)/100
            }
            for (y in 0 until h) {
                var line = 0
                for (x in 0 until w) {
                    line += gray[y*w+x]
                    sum[(y+1)*stride+x+1] = sum[y*stride+x+1] + line
                }
            }
            var left = w
            var right = 0
            var top = h
            var bottom = 0
            var dark = 0
            for (y in 0 until h) {
                val a = maxOf(0, y-14)
                val b = minOf(h, y+15)
                for (x in 0 until w) {
                    val l = maxOf(0, x-14)
                    val r = minOf(w, x+15)
                    val area = sum[b*stride+r] - sum[a*stride+r] - sum[b*stride+l] + sum[a*stride+l]
                    val contrast = area / ((r-l)*(b-a)) - gray[y*w+x]
                    gray[y*w+x] = ((contrast-18)*5).coerceIn(0, 255)
                    if (contrast > 40) {
                        dark++
                        left = minOf(left,x)
                        right = maxOf(right,x)
                        top = minOf(top,y)
                        bottom = maxOf(bottom,y)
                    }
                }
            }
            if (dark <= 24 || right <= left || bottom <= top) return null
            val width = right-left+1
            val height = bottom-top+1
            return Ink(width, height, ByteArray(width*height) { gray[(top + it/width)*w + left + it%width].toByte() })
        }
    }
}
