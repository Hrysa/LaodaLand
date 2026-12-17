package com.laoda.launcher.bili

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import org.json.JSONObject
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Disk and AndroidKeyStore access are restricted to background workers. No backup/plaintext fallback. */
class BiliAccountStore(context: Context) {
    private val file = AtomicFile(File(context.noBackupFilesDir, "bilibili-account.enc"))
    private fun key(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").apply {
            init(KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM).setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE).build())
        }.generateKey()
    }
    fun load(): BiliAccount? = synchronized(LOCK) {
        if (!file.baseFile.exists()) return@synchronized null
        val bytes = file.readFully(); require(bytes.size > 29 && bytes[0] == 1.toByte())
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes.copyOfRange(1, 13)))
        val o = JSONObject(String(cipher.doFinal(bytes.copyOfRange(13, bytes.size)), Charsets.UTF_8))
        BiliAccount(o.getLong("uid"), o.getString("name"), o.optBoolean("vip"), o.getJSONArray("cookies"))
    }
    fun save(account: BiliAccount) = synchronized(LOCK) {
        val bytes = JSONObject().put("uid", account.uid).put("name", account.name).put("vip", account.vip)
            .put("cookies", account.cookies).toString().toByteArray(Charsets.UTF_8)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding"); cipher.init(Cipher.ENCRYPT_MODE, key())
        val stream = file.startWrite()
        try { stream.write(byteArrayOf(1) + cipher.iv + cipher.doFinal(bytes)); file.finishWrite(stream) }
        catch (error: Exception) { file.failWrite(stream); throw error }
    }
    fun clear() = synchronized(LOCK) { file.delete() }
    companion object { private const val ALIAS = "laoda.bilibili-account.v1"; private val LOCK = Any() }
}
