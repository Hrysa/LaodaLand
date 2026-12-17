package com.laoda.launcher.cloud

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Called on the cloud worker only. No plaintext fallback or Android backup. */
class CloudAccountStore(context: Context, private val storageName: String = "cloud-accounts") {
    private val file = AtomicFile(File(context.noBackupFilesDir, "$storageName.enc"))
    private val alias = "laoda.$storageName.v1"

    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        }.generateKey()
    }

    fun load(): List<CloudAccount> = synchronized(lock) {
        val bytes = try { file.readFully() } catch (_: java.io.FileNotFoundException) { return@synchronized emptyList() }
        require(bytes.size > 29 && bytes[0] == 1.toByte())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes.copyOfRange(1, 13)))
        val list = JSONArray(String(cipher.doFinal(bytes.copyOfRange(13, bytes.size)), Charsets.UTF_8))
        (0 until list.length()).map { i -> list.getJSONObject(i).let {
            CloudAccount(it.getString("id"), it.getString("userId"), it.getString("name"), it.getJSONArray("cookies"))
        } }
    }

    private fun save(accounts: List<CloudAccount>) {
        val data = JSONArray().also { array -> accounts.forEach {
            array.put(JSONObject().put("id", it.id).put("provider", "quark").put("userId", it.userId)
                .put("name", it.name).put("cookies", it.cookies))
        } }.toString().toByteArray(Charsets.UTF_8)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key())
        val bytes = byteArrayOf(1) + cipher.iv + cipher.doFinal(data)
        val stream = file.startWrite()
        try { stream.write(bytes); file.finishWrite(stream) }
        catch (failure: Exception) { file.failWrite(stream); throw failure }
    }

    fun upsert(account: CloudAccount): CloudAccount = synchronized(lock) {
        val all = load().toMutableList()
        val existing = all.firstOrNull { it.userId == account.userId }
        val stored = CloudAccount(existing?.id ?: account.id, account.userId, existing?.name ?: account.name, account.cookies)
        all.removeAll { it.id == stored.id }; all += stored; save(all)
        stored
    }
    fun updateCookies(id: String, cookies: JSONArray): Unit = synchronized(lock) {
        val all = load()
        if (all.any { it.id == id }) save(all.map { if (it.id == id) CloudAccount(it.id, it.userId, it.name, cookies) else it })
    }
    fun rename(id: String, name: String) = synchronized(lock) { save(load().map { if (it.id == id) CloudAccount(it.id, it.userId, name, it.cookies) else it }) }
    fun remove(id: String) = synchronized(lock) { save(load().filterNot { it.id == id }) }
    companion object { private val lock = Any() }
}
