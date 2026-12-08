package com.wisp.study.remote

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.longOrNull

// A JSON value as the tools answer it. The protocol only grows within one `v`, so the screens read the
// fields they know and pass over the rest instead of decoding into fixed types.

val wireJson = Json { ignoreUnknownKeys = true; isLenient = false }

fun parseJson(bytes: ByteArray): JsonElement? = try { wireJson.parseToJsonElement(bytes.toString(Charsets.UTF_8)) } catch (_: Exception) { null }

fun parseJson(text: String): JsonElement? = try { wireJson.parseToJsonElement(text) } catch (_: Exception) { null }

fun JsonElement.encoded(): String = wireJson.encodeToString(JsonElement.serializer(), this)

/** The field `key` of an object, JSON null when it is missing or this is not an object. */
fun JsonElement?.at(key: String): JsonElement = (this as? JsonObject)?.get(key) ?: JsonNull

fun JsonElement?.at(index: Int): JsonElement = (this as? JsonArray)?.getOrNull(index) ?: JsonNull

val JsonElement?.isNull: Boolean get() = this == null || this is JsonNull

/** A string, or null when this is missing or not a string. */
val JsonElement?.str: String? get() = (this as? JsonPrimitive)?.takeIf { it.isString }?.content

/** The text of a field, empty when it is missing or not a text. */
val JsonElement?.text: String get() = str ?: ""

val JsonElement?.double: Double? get() = (this as? JsonPrimitive)?.takeIf { !it.isString }?.doubleOrNull

val JsonElement?.long: Long? get() = (this as? JsonPrimitive)?.takeIf { !it.isString }?.let { it.longOrNull ?: it.doubleOrNull?.toLong() }

val JsonElement?.int: Int? get() = long?.toInt()

val JsonElement?.bool: Boolean? get() = (this as? JsonPrimitive)?.takeIf { !it.isString }?.booleanOrNull

val JsonElement?.list: List<JsonElement> get() = (this as? JsonArray) ?: emptyList()

val JsonElement?.fields: Map<String, JsonElement> get() = (this as? JsonObject) ?: emptyMap()

/** A JSON value of a Kotlin one: maps, lists, strings, numbers, booleans and null. */
fun toJson(value: Any?): JsonElement = when (value) {
    null -> JsonNull
    is JsonElement -> value
    is String -> JsonPrimitive(value)
    is Number -> JsonPrimitive(value)
    is Boolean -> JsonPrimitive(value)
    is Map<*, *> -> JsonObject(value.entries.associate { (k, v) -> k.toString() to toJson(v) })
    is Iterable<*> -> JsonArray(value.map(::toJson))
    is Array<*> -> JsonArray(value.map(::toJson))
    else -> JsonPrimitive(value.toString())
}

fun jsonOf(vararg pairs: Pair<String, Any?>): JsonObject = JsonObject(linkedMapOf(*pairs.map { (k, v) -> k to toJson(v) }.toTypedArray()))

/** This object with `key` set to `value`. */
fun JsonElement?.with(key: String, value: Any?): JsonObject = JsonObject(LinkedHashMap(fields).apply { put(key, toJson(value)) })
