# PC Specs Checker

[Скачать для Windows x64](https://github.com/ASIRIXLUV/pc-specs-checker/raw/refs/heads/main/PCSpecsChecker.exe)

Портативное приложение на Rust с чёрно-белым интерфейсом для Windows 10 (1703+) и Windows 11. Откройте `PCSpecsChecker.exe` и нажмите **«Начать проверку»**. Сбор данных начинается только по этой команде. Установка и права администратора не требуются.

![Стартовый экран PC Specs Checker 2.1](start.png)

В сводке отображаются процессор и число ядер и потоков, видеокарты и их выделенная память, ОЗУ, системная плата, локальные тома и версия Windows. Данные читаются локально через Win32 и DXGI. Объёмы указаны в ГиБ и ТиБ.

| Действие после проверки | Клавиши |
| --- | --- |
| Обновить характеристики | F5 |
| Копировать текст отчёта | Ctrl+C |
| Сохранить отчёт в выбранный файл UTF-8 | Ctrl+S |

Актуальная версия собирается через Cargo. Файлы C++ и CMake относятся к первой версии.

## Сборка

В Windows с Rust 1.89+ и инструментами Visual Studio для компоновки выполните:

```powershell
cargo build --release --locked
.\target\release\PCSpecsChecker.exe
```

Для проверки интерфейса запустите `./smoke.ps1 ./target/release/PCSpecsChecker.exe` в PowerShell 7. Тест использует буфер обмена и временный файл.
