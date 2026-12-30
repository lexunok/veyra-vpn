# Veyra VPN на Android

[Обзор](../README.md) · [План](roadmap.md)

## Решение для 0.2

Сборка Linux использует iced 0.14. При проверке `cargo check -p veyra-ui --target aarch64-linux-android` библиотека android-activity требует выбрать тип Activity. Повторная проверка с функцией `native-activity` дошла до iced_winit 0.14.1. Он импортирует недоступный для Android модуль `winit::platform::modifier_supplement` и вызывает отсутствующие методы обработки клавиатуры. APK с iced не собирался. Поддержку отдельного форка пока не планируем.

Вместо этого [Kotlin и Compose](../apps/android/app/src/main/java/dev/veyra/vpn/MainActivity.kt) отвечают за экран, сохранение черновика при пересоздании Activity и файл в приватной папке приложения. [JNI](../crates/veyra-android/src/lib.rs) передаёт адрес и подпись в [Rust](../crates/veyra-core/src/lib.rs). Правила валидации и формат TOML одинаковы на двух платформах. Профиль не содержит ключей. Приложение не запрашивает сетевые разрешения и не создаёт туннель.

## Сборка из корня проекта

На Linux x86-64 нужны Rust, JDK 21, Gradle 9.3.1, Android SDK 36.1 и NDK r27c. Задайте переменные JAVA_HOME, ANDROID_HOME и ANDROID_NDK_HOME для своих каталогов. Gradle запускает [скрипт сборки Rust](../apps/android/build-native.sh) до упаковки APK.

```sh
rustup target add aarch64-linux-android x86_64-linux-android
gradle -p apps/android :app:assembleDebug
```

Результат — `apps/android/app/build/outputs/apk/debug/app-debug.apk` для arm64-v8a и x86_64. Минимальный API 26. Для установки на выбранный эмулятор задайте ANDROID_SERIAL и выполните команды из корня.

```sh
adb install -r apps/android/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n dev.veyra.vpn/.MainActivity
```

## Ручная проверка

1. На чистой установке убедиться, что нет адреса и выбранной страны.
2. Попробовать сохранить пустой адрес. Проверить сообщение валидации.
3. Ввести домен без локации. Свернуть и открыть приложение, проверить черновик.
4. Сохранить запись, остановить процесс и открыть приложение заново. Сверить адрес.
5. Удалить запись, проверить возврат к пустому состоянию.

## Результат проверки 0.2.0

На отдельном эмуляторе Android 16 (API 36, x86_64) выполнены все пять пунктов. После холодного запуска приложение прочитало сохранённый адрес, а после удаления файла вернулось к пустому профилю. Подпись debug APK проверена через apksigner. В APK присутствуют обе библиотеки Rust. Запуск ARM64 на физическом устройстве пока не проверялся.

[Главный экран на Android](android.png)
