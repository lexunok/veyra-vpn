package dev.veyra.vpn

import android.os.Bundle
import android.util.AtomicFile
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.*
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import java.io.File
import java.io.IOException

private val mint = Color(0xff42e8b4)
private val muted = Color(0xffa2adb7)
private val panel = Color(0xff1a1f24)
private val background = Color(0xff101316)

internal object Core {
    init { System.loadLibrary("veyra_android") }
    external fun encode(address: String, location: String): String
    external fun decode(toml: String): String
}

private class Store(path: File) {
    private val file = AtomicFile(path)

    fun load(): List<String> = if (file.baseFile.exists()) {
        Core.decode(file.readFully().decodeToString()).split('\n', limit = 2)
    } else listOf("", "")

    fun save(address: String, location: String) {
        val bytes = Core.encode(address, location).encodeToByteArray()
        val out = file.startWrite()
        try {
            out.write(bytes)
            file.finishWrite(out)
        } catch (e: IOException) {
            file.failWrite(out)
            throw e
        }
    }

    fun clear() {
        file.delete()
        if (file.baseFile.exists()) throw IOException()
    }
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val store = Store(File(filesDir, "server.toml"))
        setContent {
            MaterialTheme(colorScheme = darkColorScheme(primary = mint, background = background, surface = panel)) {
                Surface(Modifier.fillMaxSize(), color = background) { Client(store) }
            }
        }
    }
}

@Composable
private fun Client(store: Store) {
    val initial = remember { runCatching { store.load() } }
    var profile by remember { mutableStateOf(initial.getOrDefault(listOf("", ""))) }
    var editing by rememberSaveable { mutableStateOf(false) }
    var address by rememberSaveable { mutableStateOf("") }
    var location by rememberSaveable { mutableStateOf("") }
    var error by rememberSaveable { mutableStateOf("") }
    val configured = profile.first().isNotBlank()

    fun commit(remove: Boolean) {
        try {
            if (remove) store.clear() else store.save(address, location)
            profile = store.load()
            editing = false
        } catch (e: IllegalArgumentException) {
            error = e.message ?: "Проверьте адрес"
        } catch (_: IOException) {
            error = "Не удалось записать профиль"
        }
    }

    BackHandler(enabled = editing) { editing = false }
    Column(
        Modifier.fillMaxSize().safeDrawingPadding().imePadding()
            .verticalScroll(rememberScrollState()).padding(18.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Canvas(Modifier.size(32.dp)) {
                repeat(3) { i ->
                    val y = size.height * (0.32f + 0.21f * i)
                    drawPath(Path().apply {
                        moveTo(0f, y)
                        cubicTo(size.width*.35f, y-size.height*.42f, size.width*.65f, y+size.height*.32f, size.width, y-4f)
                    }, mint, style = Stroke(3.dp.toPx(), cap = StrokeCap.Round))
                }
            }
            Spacer(Modifier.width(10.dp))
            Text("Veyra VPN", fontSize = 23.sp, fontWeight = FontWeight.Bold)
            Spacer(Modifier.weight(1f))
            Text("Отключено", color = muted, fontSize = 13.sp)
        }
        if (initial.isFailure) {
            Text("Не удалось прочитать server.toml. Исходный файл сохранён.", color = MaterialTheme.colorScheme.error)
        } else if (editing) {
            Text("Профиль сервера", style = MaterialTheme.typography.headlineSmall)
            Text("Укажите только адрес. Не вводите ключи или пароли.", color = muted)
            OutlinedTextField(address, { address = it; error = "" }, Modifier.fillMaxWidth(),
                label = { Text("IP или домен") }, singleLine = true,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri))
            OutlinedTextField(location, { location = it; error = "" }, Modifier.fillMaxWidth(),
                label = { Text("Локация · необязательно") }, singleLine = true)
            if (error.isNotEmpty()) Text(error, color = MaterialTheme.colorScheme.error)
            Row {
                Button({ commit(false) }) { Text("Сохранить") }
                TextButton({ editing = false }) { Text("Отмена") }
            }
            if (configured) TextButton({ commit(true) }) { Text("Удалить адрес", color = Color(0xffff7984)) }
        } else {
            Column(
                Modifier.fillMaxWidth().background(
                    Brush.linearGradient(listOf(Color(0xff152729), Color(0xff236260))),
                    RoundedCornerShape(22.dp)
                ).padding(22.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                Text(if (configured) "Сервер сохранён" else "Нет профиля", fontSize = 24.sp, fontWeight = FontWeight.Bold)
                Text("VPN пока недоступен")
                Button({
                    address = profile[0]
                    location = profile[1]
                    error = ""
                    editing = true
                }) { Text(if (configured) "Изменить сервер" else "Добавить сервер") }
            }
            Column(Modifier.fillMaxWidth().background(panel, RoundedCornerShape(18.dp)).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text("Сервер", fontSize = 19.sp, fontWeight = FontWeight.Bold)
                Text("Адрес", color = muted)
                Text(profile[0].ifEmpty { "Не задан" })
                Text("Локация", color = muted)
                Text(profile[1].ifEmpty { "Не указана" })
            }
            Text("В этой версии можно сохранить адрес сервера. Трафик идёт через обычное подключение.", color = muted)
        }
    }
}
