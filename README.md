# pusk — Puskach

[English](#english) | [Русский](#русский)

---

<a name="english"></a>

## English

**pusk** is a lightweight launcher and updater for desktop applications deployed on SMB/CIFS network shares.  
Single binary, multi-app configuration, one-value version switching, local cache.

It is designed for corporate environments where:
- Users have **no admin rights** (cannot install software)
- Applications are served from **SMB shares** or copied via **Group Policy** to local machines
- Version updates should be **safe and reversible**

### How it works

1. Admin deploys a new version: `pusk init myapp` (moves `myapp/` to SMB, updates config)
2. User launches `pusk launch myapp`
3. `pusk` reads `pusk.toml` → finds `smb_root`, gets `current_version` for `myapp`
4. Resolves the executable: the local cache when the version is cached, otherwise SMB. With `prefetch_on_launch`, a missing version is copied into `%LOCALAPPDATA%\pusk\cache` first, with progress.
5. If a cached executable cannot be started (for example, blocked by AppLocker), `pusk` retries it directly from SMB.
6. With `wait_for_start` (or `--wait`), `pusk` stays alive and shows progress until the application opens its first window.
7. Optional background daemon prefetches new versions.

### Commands

| Command | Description |
|---------|-------------|
| `pusk init <app>` | Register app in config, extract version from PE, move to SMB |
| `pusk deploy <app>` | Deploy a new version of a registered application |
| `pusk launch <app>` | Launch the specified application (`--wait` to follow startup) |
| `pusk prefetch <app>` | Download current version to local cache |
| `pusk daemon` | Run in foreground: periodically checks config and prefetches new versions |
| `pusk daemon register` | Register as Windows service (auto-start, requires admin) |
| `pusk daemon unregister` | Unregister Windows service (requires admin) |
| `pusk daemon start` | Start the service |
| `pusk daemon stop` | Stop the service |
| `pusk daemon status` | Show service status |
| `pusk schedule install\|remove\|status` | Manage Windows Scheduled Task (alternative to service) |
| `pusk info [app]` | Show current versions (all or for one app) |
| `pusk install-path` | Add pusk.exe directory to user PATH |
| `pusk remove <app>` | Remove application: deletes SMB files, cache, config entry |
| `pusk remove --all` | Remove all applications and their caches |
| `pusk cache clear [app]` | Clear local cache (all apps or specified) |

### Quick start

```bash
# 1. Place your app next to pusk.exe
#    \\server\share\myapp\
#    \\server\share\myapp\myapp.exe
#    \\server\share\pusk.exe

# 2. Initialize and deploy
pusk init myapp
#    → Detects version from myapp.exe metadata (e.g. 1.0.0)
#    → Creates pusk.toml with smb_root = current dir
#    → Moves myapp/ to apps/myapp/1.0.0/
#    → Extracts icon to apps/myapp/icon.ico
#    → Sets current_version = "1.0.0"

# 3. Launch the app
pusk launch myapp
```

#### Adding another app to an existing config

```bash
# Place the new app directory next to pusk.exe
pusk init otherapp
#    → Merges into existing pusk.toml (comments preserved)
#    → Moves to apps/otherapp/2.0.0/
#    → Sets current_version = "2.0.0"
```

#### Copy instead of move

```bash
pusk init myapp --copy -c
#    → Copies files instead of moving (source directory preserved)
```

#### Force redeploy

If the app already exists on SMB, `pusk init` (or `pusk deploy`) refuses to overwrite:

```bash
pusk init myapp --force -f
#    → Overwrites existing files on SMB
```

#### Deploying new versions

For a registered app, deploy a newer version without re-creating the config:

```bash
# Place the new version directory next to pusk.exe
pusk deploy myapp
#    → Detects version from PE metadata
#    → Copies/moves to apps/myapp/2.0.0/
#    → Writes hash.txt for cache staleness detection
#    → Updates current_version in config

# Explicit version (when PE metadata is missing)
pusk deploy myapp --version 4.2.0

# Custom source directory
pusk deploy myapp --dir "C:\builds\myapp-4.2.0"
```

#### Remembered source

An explicit `--dir` or `--file` passed to `init` or `deploy` is saved as
`source_dir` in `[apps.X]` after a successful deployment. Later `pusk deploy myapp`
automatically uses that saved directory and executable name; pass `--dir` or
`--file` again to switch the app to another source.

`--dir` and `--file` are mutually exclusive. Moving remains the default (use
`--copy` to keep the source), so the next build must recreate the source at the
same path before the next deploy. If the saved source is missing, `pusk` reports
an error instead of silently falling back to `<pusk_dir>/<app>`. The implicit
`<pusk_dir>/<app>` source is not saved.

#### Launch arguments

Persist default launch arguments for an app with `init`/`deploy` (stored in `[apps.X].args`), using `--` to mark the start of the argument list:

```bash
pusk init myapp -- --minimized --port=8080
pusk deploy myapp -- --minimized --port=8080   # updates args on redeploy
```

Pass extra one-off arguments at launch time — they're appended after the configured ones for that run only, without touching the config:

```bash
pusk launch myapp -- --debug
```

#### Launch progress and startup wait

`pusk` exits as soon as the application process is created by default. For apps started directly from SMB the first window can take a while to appear; the optional wait mode keeps `pusk` alive and shows what is happening:

```bash
pusk launch myapp --wait        # wait for the app window and show progress
pusk launch myapp --no-wait     # override wait_for_start = true for this run
```

Enable it permanently in `pusk.toml`:

```toml
[general]
wait_for_start = true
startup_timeout_seconds = 60    # 0 = wait until the process exits
prefetch_on_launch = true       # copy a missing version to cache first
```

Behaviour:

- started from a terminal → a spinner with elapsed time in the console;
- started from a shortcut → `pusk` hides the console window created for it and
  shows a small dark splash with the app icon, name, version, elapsed time and a
  single accent progress line;
- waiting ends when the app shows its first visible window; `Esc` or `—` hides
  the splash without killing the app;
- if the app exits with a non-zero code before showing a window, `pusk` reports
  the exit code; without a console errors appear in a message box;
- console applications are detected from their PE subsystem and are not waited
  for (there is no window to expect);
- `startup_timeout_seconds` only stops waiting — the application keeps loading.

With `prefetch_on_launch = true` a version missing from the local cache is
copied first, with progress (console bar or the splash progress line), and the
application is then started from the local cache as well.

`pusk.exe` is a regular console program: in `cmd`, PowerShell or Windows
Terminal output, multi-line logs, encoding and input behave exactly like any
other CLI tool. When started from a shortcut, Windows creates a console window
for it; `pusk` hides that window immediately and uses the splash or an error
dialog instead.

### Configuration — `pusk.toml`

```toml
[general]
smb_root = "\\\\server\\share\\App"
cache_root = "%LOCALAPPDATA%\\pusk\\cache"
check_interval_seconds = 300
prefetch_enabled = true
cache_enabled = true           # false = always run from SMB
max_cached_versions = 3
log_level = "info"
wait_for_start = false         # true = wait for the app window on launch
startup_timeout_seconds = 60   # 0 = no timeout
prefetch_on_launch = false     # copy a missing version to cache on launch

[apps.myapp]
exe_name = "myapp.exe"
current_version = "1.1.0"
args = []
source_dir = "C:\\builds\\myapp"   # saved after explicit --dir/--file

[apps.otherapp]
exe_name = "otherapp.exe"
current_version = "2.0.0"
args = []
```

Environment variables (`%VAR%`) in `cache_root` are expanded automatically.

Version switch: one `current_version` value in `pusk.toml`; all files of a version are deployed before the switch.

### Architecture

```
SMB_SHARE/
├── pusk.exe
├── pusk.toml
├── myapp/             ← source for `pusk init myapp`
│   └── myapp.exe
└── apps/              ← deployed applications
    ├── myapp/
    │   ├── icon.ico   ← extracted icon
    │   └── 1.0.0/
    │       ├── myapp.exe
    │       └── hash.txt      ← SHA-256 of myapp.exe (cache staleness)
    └── otherapp/
        └── 2.0.0/
            ├── otherapp.exe
            └── hash.txt
```

### Rollback

Change `current_version` in `pusk.toml` to the previous version:

```toml
# Before
[apps.myapp]
current_version = "1.1.0"

# After rollback
[apps.myapp]
current_version = "1.0.0"
```

Old version directories remain on SMB — the user will fetch the old version on next launch.

### Cache / SMB fallback

If the executable in the local cache **cannot be launched** (e.g. blocked by AppLocker / Software Restriction Policies), `pusk` automatically falls back to running it **directly from the SMB share**.

Set `cache_enabled = false` in `pusk.toml` to completely skip the cache:

```toml
[general]
cache_enabled = false
```

### Local cache

```text
%LOCALAPPDATA%\pusk\cache\
└── myapp\
    └── 1.0.0\
        ├── myapp.exe
        ├── hash.txt      ← copied from SMB
        └── version.lock  ← presence = valid cache entry
```

- Location: `%LOCALAPPDATA%\pusk\cache\<app>\<version>\`
- Marker file: `version.lock` (presence = valid cache entry)
- Retention: `max_cached_versions` in config (default 3)
- Pruning happens automatically after a successful prefetch

### Cache staleness detection

Every deployed version has a `hash.txt` file (SHA-256 of the executable). When a user launches an app:

1. `pusk` reads `hash.txt` from both the local cache and the SMB share
2. If they differ (admin deployed a new version on SMB, user has an old cache) → **warns** and falls back to launching from SMB
3. If either `hash.txt` is missing → assumes the cache is fresh

This means the user always runs the correct version, even when the cache is outdated.

```bash
# Force cache refresh
pusk cache clear myapp
pusk prefetch myapp
```

### Windows service

For unattended operation, `pusk` can be registered as a Windows service that starts automatically on boot and prefetches new versions in the background.

```bash
# Register (run as admin, once per machine)
pusk daemon register

# Check status
pusk daemon status

# Stop / start
pusk daemon stop
pusk daemon start

# Unregister (run as admin)
pusk daemon unregister
```

The service runs under SYSTEM account. Config is loaded from `pusk.toml` next to `pusk.exe` on the SMB share.

For interactive debugging, `pusk daemon` (without subcommands) runs in foreground mode with Ctrl+C support.

### Documentation

Module documentation: <https://docs.rs/puskach>

### Platform support

`pusk.exe` targets Windows. The crate compiles on other platforms for checks
and documentation, but the binary exits with an error there.

### Prebuilt binary

Tagged versions are built by GitHub Actions and attached to the
[Releases](https://github.com/v1grom/puskach/releases) page as `pusk.exe`
together with a `pusk.exe.sha256` checksum. The binary links the C runtime
statically, so the Microsoft Visual C++ Redistributable is not required.

### Build from source

```bash
cargo build --release
# Binary: target/release/pusk.exe
```

---

<a name="русский"></a>

## Русский

**pusk** — лёгкий лаунчер и обновлятор для настольных приложений на SMB/CIFS сетевых шарах.  
Один бинарник, мульти-апп конфиг, переключение версий одной записью, локальный кэш.

Разработан для корпоративной среды, где:
- Пользователи **без прав администратора** (не могут устанавливать программы)
- Приложения распространяются через **SMB-шары** или копируются через **Group Policy**
- Обновления должны быть **безопасными и откатываемыми**

### Как это работает

1. Админ разворачивает новую версию: `pusk init myapp` (перемещает `myapp/` на SMB, обновляет конфиг)
2. Пользователь запускает `pusk launch myapp`
3. `pusk` читает `pusk.toml` → находит `smb_root`, берёт `current_version` для `myapp`
4. Выбирает исполняемый файл: локальный кэш, если версия там есть, иначе SMB. С `prefetch_on_launch` отсутствующая версия сначала копируется в `%LOCALAPPDATA%\pusk\cache` с прогрессом.
5. Если файл из кэша не запускается (например, блокирует AppLocker), `pusk` повторяет запуск напрямую с SMB.
6. С `wait_for_start` (или `--wait`) `pusk` остаётся запущенным и показывает прогресс до появления первого окна приложения.
7. Фоновый демон (опционально) префетчит новые версии.

### Команды

| Команда | Описание |
|---------|----------|
| `pusk init <app>` | Зарегистрировать приложение, извлечь версию из PE, переместить на SMB |
| `pusk deploy <app>` | Развернуть новую версию зарегистрированного приложения |
| `pusk launch <app>` | Запустить приложение (`--wait` — дождаться окна) |
| `pusk prefetch <app>` | Скачать текущую версию в кэш |
| `pusk daemon` | Фоновый режим: периодически проверяет конфиг и префетчит |
| `pusk daemon register` | Зарегистрировать как Windows service (автостарт, нужен admin) |
| `pusk daemon unregister` | Удалить Windows service (нужен admin) |
| `pusk daemon start` | Запустить service |
| `pusk daemon stop` | Остановить service |
| `pusk daemon status` | Показать статус service |
| `pusk schedule install\|remove\|status` | Управление запланированной задачей Windows (вместо службы) |
| `pusk info [app]` | Показать текущие версии (все или одного приложения) |
| `pusk install-path` | Добавить директорию pusk.exe в PATH |
| `pusk remove <app>` | Удалить приложение: SMB файлы, кэш, запись в конфиге |
| `pusk remove --all` | Удалить все приложения и их кэши |
| `pusk cache clear [app]` | Очистить локальный кэш (все приложения или указанное) |

### Быстрый старт

```bash
# 1. Положите приложение рядом с pusk.exe
#    \\server\share\myapp\
#    \\server\share\myapp\myapp.exe
#    \\server\share\pusk.exe

# 2. Инициализация и развёртывание
pusk init myapp
#    → Определяет версию из метаданных myapp.exe (напр. 1.0.0)
#    → Создаёт pusk.toml с smb_root = текущая директория
#    → Перемещает myapp/ в apps/myapp/1.0.0/
#    → Извлекает иконку в apps/myapp/icon.ico
#    → Ставит current_version = "1.0.0"

# 3. Запуск приложения
pusk launch myapp
```

#### Добавление второго приложения

```bash
# Положите папку рядом с pusk.exe
pusk init otherapp
#    → Дополняет существующий pusk.toml (комментарии сохраняются)
#    → Перемещает в apps/otherapp/2.0.0/
#    → Ставит current_version = "2.0.0"
```

#### Копирование вместо перемещения

```bash
pusk init myapp --copy -c
#    → Копирует файлы вместо перемещения (исходная папка сохраняется)
```

#### Принудительная перезапись

Если приложение уже существует на SMB, `pusk init` (или `pusk deploy`) отказывается перезаписывать:

```bash
pusk init myapp --force -f
#    → Перезаписывает существующие файлы на SMB
```

#### Развёртывание новой версии

Для зарегистрированного приложения можно развернуть новую версию без пересоздания конфига:

```bash
# Положите новую версию рядом с pusk.exe
pusk deploy myapp
#    → Определяет версию из PE-метаданных
#    → Копирует/перемещает в apps/myapp/2.0.0/
#    → Записывает hash.txt для проверки актуальности кэша
#    → Обновляет current_version в конфиге

# Явное указание версии (если в PE нет метаданных)
pusk deploy myapp --version 4.2.0

# Другой исходный каталог
pusk deploy myapp --dir "C:\builds\myapp-4.2.0"
```

#### Запоминание источника

Явно указанные в `init` или `deploy` параметры `--dir` / `--file` после успешного
деплоя сохраняются в `[apps.X].source_dir` вместе с именем exe. Следующий
`pusk deploy myapp` автоматически берёт сохранённый каталог; чтобы сменить
источник, снова укажите `--dir` или `--file`.

`--dir` и `--file` взаимоисключающие. Перемещение остаётся поведением по
умолчанию (`--copy` сохраняет исходник), поэтому перед следующим деплоем сборка
должна снова создать файлы по тому же пути. Если сохранённый источник
отсутствует, `pusk` сообщает об ошибке и не переключается молча на
`<pusk_dir>/<app>`. Неявный источник `<pusk_dir>/<app>` не запоминается.

#### Аргументы запуска

Аргументы по умолчанию для приложения сохраняются в `[apps.X].args` через `init`/`deploy` — используйте `--`, чтобы обозначить начало списка аргументов:

```bash
pusk init myapp -- --minimized --port=8080
pusk deploy myapp -- --minimized --port=8080   # обновляет args при редеплое
```

Разовые дополнительные аргументы можно передать прямо при запуске — они добавляются после сохранённых, только для этого запуска, конфиг не меняется:

```bash
pusk launch myapp -- --debug
```

#### Прогресс запуска и ожидание окна

По умолчанию `pusk` завершается сразу после создания процесса приложения. При запуске прямо с SMB первое окно может появляться заметно позже, поэтому есть опциональный режим ожидания:

```bash
pusk launch myapp --wait        # дождаться окна и показать прогресс
pusk launch myapp --no-wait     # не ждать, даже если wait_for_start = true
```

Включить постоянно в `pusk.toml`:

```toml
[general]
wait_for_start = true
startup_timeout_seconds = 60    # 0 = ждать, пока процесс не завершится
prefetch_on_launch = true       # сначала скопировать отсутствующую версию в кэш
```

Как это выглядит:

- запуск из терминала → спиннер с прошедшим временем в консоли;
- запуск из ярлыка → `pusk` сразу скрывает созданную для него консоль и
  показывает небольшой тёмный сплэш с иконкой приложения, названием, версией,
  временем и одной акцентной полосой прогресса;
- ожидание заканчивается, когда у приложения появляется первое видимое окно;
  `Esc` или `—` скрывают сплэш, приложение при этом не завершается;
- если приложение завершилось с ненулевым кодом до появления окна, `pusk`
  сообщает код; без консоли ошибки показываются в окне сообщения;
- консольные приложения определяются по PE-подсистеме и не ожидаются (окна у них нет);
- `startup_timeout_seconds` только прекращает ожидание — приложение продолжает загружаться.

С `prefetch_on_launch = true` отсутствующая в кэше версия сначала копируется с
прогрессом (полоса в консоли или в сплэше), после чего приложение запускается
уже с локального диска.

`pusk.exe` — обычная консольная программа: в `cmd`, PowerShell и Windows
Terminal вывод, многострочные логи, кодировка и ввод работают как у любого
CLI-инструмента. При запуске из ярлыка Windows создаёт для неё консольное окно;
`pusk` сразу скрывает его и использует сплэш или диалог ошибки.

### Конфигурация — `pusk.toml`

```toml
[general]
smb_root = "\\\\server\\share\\App"
cache_root = "%LOCALAPPDATA%\\pusk\\cache"
check_interval_seconds = 300
prefetch_enabled = true
cache_enabled = true          # false = всегда запускать с SMB
max_cached_versions = 3
log_level = "info"
wait_for_start = false         # true = дожидаться окна приложения
startup_timeout_seconds = 60   # 0 = без ограничения
prefetch_on_launch = false     # копировать отсутствующую версию в кэш при запуске

[apps.myapp]
exe_name = "myapp.exe"
current_version = "1.1.0"
args = []
source_dir = "C:\\builds\\myapp"   # сохраняется после явного --dir/--file
```

Переменные окружения (`%VAR%`) в `cache_root` раскрываются автоматически.

Переключение версии: одна запись `current_version` в `pusk.toml`; файлы новой версии разворачиваются до переключения.

### Архитектура

```
SMB_SHARE/
├── pusk.exe
├── pusk.toml
├── myapp/             ← источник для `pusk init myapp`
│   └── myapp.exe
└── apps/              ← развёрнутые приложения
    ├── myapp/
    │   ├── icon.ico   ← извлечённая иконка
    │   └── 1.0.0/
    │       ├── myapp.exe
    │       └── hash.txt      ← SHA-256 myapp.exe (проверка актуальности)
    └── otherapp/
        └── 2.0.0/
            ├── otherapp.exe
            └── hash.txt
```

### Откат версии

Поменяйте `current_version` в `pusk.toml` на предыдущую версию.
Старые папки остаются на SMB — при следующем запуске пользователь получит старую версию.

```toml
# Было
[apps.myapp]
current_version = "1.1.0"

# Стало (откат)
[apps.myapp]
current_version = "1.0.0"
```

### Кэш / SMB фолбэк

Если исполняемый файл в локальном кэше **не запускается** (например, AppLocker / Software Restriction Policies), `pusk` автоматически переключается на запуск напрямую с SMB-шары.

```toml
[general]
cache_enabled = false
```

### Локальный кэш

```text
%LOCALAPPDATA%\pusk\cache\
└── myapp\
    └── 1.0.0\
        ├── myapp.exe
        ├── hash.txt      ← скопирован с SMB
        └── version.lock  ← наличие = валидная запись кэша
```

- **Где лежит:** `%LOCALAPPDATA%\pusk\cache\<app>\<version>\`
- **Маркер:** файл `version.lock`
- **Сколько хранить:** `max_cached_versions` в конфиге (по умолчанию 3)
- **Очистка:** автоматически после успешного префетча

### Проверка актуальности кэша

У каждой развёрнутой версии есть файл `hash.txt` (SHA-256 исполняемого файла). При запуске приложения:

1. `pusk` читает `hash.txt` из локального кэша и с SMB-шары
2. Если хэши различаются (админ развернул новую версию, а кэш устарел) → **предупреждение** и запуск с SMB
3. Если `hash.txt` отсутствует → кэш считается актуальным

```bash
# Принудительное обновление кэша
pusk cache clear myapp
pusk prefetch myapp
```

### Windows service

Для автономной работы `pusk` можно зарегистрировать как Windows service, который автоматически стартует при загрузке и префетчит приложения в фоне.

```bash
# Регистрация (от админа, разово на каждой машине)
pusk daemon register

# Проверка статуса
pusk daemon status

# Остановка / запуск
pusk daemon stop
pusk daemon start

# Удаление service (от админа)
pusk daemon unregister
```

Service работает от имени SYSTEM. Конфиг загружается из `pusk.toml` рядом с `pusk.exe` на SMB-шаре.

Для интерактивной отладки `pusk daemon` (без подкоманд) запускает foreground-режим с поддержкой Ctrl+C.

### Документация

Документация по модулям: <https://docs.rs/puskach>

### Поддержка платформ

`pusk.exe` предназначен для Windows. Крейт собирается и на других платформах
(для проверки и документации), но бинарник там завершается с ошибкой.

### Готовый бинарник

Версии с тегом собираются в GitHub Actions и публикуются на странице
[Releases](https://github.com/v1grom/puskach/releases) как `pusk.exe`
вместе с контрольной суммой `pusk.exe.sha256`. Бинарник статически линкует
C runtime, поэтому Microsoft Visual C++ Redistributable не требуется.

### Сборка из исходников

```bash
cargo build --release
# Бинарник: target/release/pusk.exe
```
