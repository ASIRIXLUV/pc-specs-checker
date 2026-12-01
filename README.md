# PC Specs Checker

Портативное приложение на C++17 для Windows 10 (1703+) и Windows 11 x64. Откройте **PCSpecsChecker.exe**. Характеристики появятся в одном окне. Установка и права администратора не требуются.

В сводке видны модель процессора, число ядер и логических процессоров, видеокарты и выделенная видеопамять, доступная системе ОЗУ, системная плата, локальные тома с буквами и версия Windows. Объёмы указаны в ГиБ и ТиБ. Данные собираются локально через Win32 и DXGI.

**F5** обновляет сводку. **Ctrl+C** копирует её в виде текста. При большом числе устройств список прокручивается колёсиком, стрелками или клавишами Page Up и Page Down.

[Скачать PCSpecsChecker.exe](https://github.com/ASIRIXLUV/pc-specs-checker/raw/refs/heads/main/PCSpecsChecker.exe)

## Сборка

В Windows с Visual Studio 2022, компонентом «Разработка классических приложений на C++» и CMake выполните из корня проекта:

```powershell
cmake -S . -B build -A x64
cmake --build build --config Release
.\build\Release\PCSpecsChecker.exe
```
