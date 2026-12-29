//! Lightweight locale-aware messaging.
//!
//! Detects the system locale at startup via the `sys-locale` crate and
//! provides user-facing strings in both Russian and English. Internal log
//! messages are not localised (kept in English).

use std::sync::OnceLock;

/// Supported languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ru,
    En,
}

static LANG: OnceLock<Lang> = OnceLock::new();

/// Initialise the global language from the system locale.
///
/// Falls back to English if the locale is not Russian.
pub fn init() {
    let lang = sys_locale::get_locale()
        .map(|l| l.starts_with("ru"))
        .unwrap_or(false);
    LANG.set(if lang { Lang::Ru } else { Lang::En }).ok();
}

/// Current language (safe to call before [`init`] — defaults to English).
fn lang() -> Lang {
    LANG.get().copied().unwrap_or(Lang::En)
}

// Error titles

pub fn err_file_access() -> &'static str {
    match lang() {
        Lang::Ru => "Ошибка доступа к файлу:",
        Lang::En => "File access error:",
    }
}

pub fn err_config() -> &'static str {
    match lang() {
        Lang::Ru => "Ошибка конфигурации:",
        Lang::En => "Configuration error:",
    }
}

pub fn err_logging_setup() -> &'static str {
    match lang() {
        Lang::Ru => "Ошибка инициализации логирования:",
        Lang::En => "Logging setup error:",
    }
}

pub fn err_file_not_found() -> &'static str {
    match lang() {
        Lang::Ru => "Файл не существует:",
        Lang::En => "File not found:",
    }
}

pub fn err_launch() -> &'static str {
    match lang() {
        Lang::Ru => "Ошибка запуска приложения:",
        Lang::En => "Application launch error:",
    }
}

pub fn err_app_already_registered(app: &str) -> String {
    match lang() {
        Lang::Ru => format!(
            "Приложение '{app}' уже зарегистрировано. Используйте --force для перезаписи."
        ),
        Lang::En => format!(
            "Application '{app}' already registered. Use --force to overwrite."
        ),
    }
}

pub fn err_version_already_deployed(app: &str, version: &str) -> String {
    match lang() {
        Lang::Ru => format!(
            "Версия '{app}' (v{version}) уже опубликована. Используйте --force для перепубликации."
        ),
        Lang::En => format!(
            "Version '{app}' (v{version}) already deployed. Use --force to redeploy."
        ),
    }
}

pub fn err_version_info_missing(path: &std::path::Path) -> String {
    match lang() {
        Lang::Ru => format!(
            "Не удалось извлечь версию из '{}'. Укажите --version вручную.",
            path.display()
        ),
        Lang::En => format!(
            "Could not extract version from '{}'. Specify --version manually.",
            path.display()
        ),
    }
}

pub fn err_executable_not_found() -> &'static str {
    match lang() {
        Lang::Ru => "Не удалось определить путь к исполняемому файлу",
        Lang::En => "Could not locate the running executable",
    }
}

pub fn err_registry() -> &'static str {
    match lang() {
        Lang::Ru => "Ошибка работы с реестром:",
        Lang::En => "Registry error:",
    }
}

pub fn err_app_not_registered(app: &str) -> String {
    match lang() {
        Lang::Ru => format!(
            "Приложение '{app}' не зарегистрировано. Используйте 'pusk init {app}'."
        ),
        Lang::En => format!(
            "Application '{app}' not registered. Use 'pusk init {app}'."
        ),
    }
}

pub fn err_stored_source_unavailable(app: &str, path: &std::path::Path) -> String {
    match lang() {
        Lang::Ru => format!(
            "Сохранённый источник для '{app}' недоступен: {}\nУкажите новый источник через --dir или --file.",
            path.display()
        ),
        Lang::En => format!(
            "Saved source for '{app}' is unavailable: {}\nSpecify a new source with --dir or --file.",
            path.display()
        ),
    }
}

// ── User-facing output ────────────────────────────────────────────────────────

pub fn msg_app_initialized(app: &str) -> String {
    match lang() {
        Lang::Ru => format!("Приложение '{app}' развёрнуто."),
        Lang::En => format!("Application '{app}' initialized."),
    }
}

pub fn msg_deploy_version(app: &str, version: &str) -> String {
    match lang() {
        Lang::Ru => format!("Версия '{app}' v{version} развёрнута."),
        Lang::En => format!("Application '{app}' updated to v{version}."),
    }
}

pub fn msg_added_to_path(path: &str) -> String {
    match lang() {
        Lang::Ru => format!("Добавлено в PATH: {path}"),
        Lang::En => format!("Added to PATH: {path}"),
    }
}

pub fn msg_path_already_includes(path: &str) -> String {
    match lang() {
        Lang::Ru => format!("Путь уже в PATH: {path}"),
        Lang::En => format!("Path already includes: {path}"),
    }
}

pub fn msg_restart_terminal() -> &'static str {
    match lang() {
        Lang::Ru => "Перезапустите терминал для применения изменений.",
        Lang::En => "Restart your terminal for changes to take effect.",
    }
}

// ── CLI help text ─────────────────────────────────────────────────────────────

pub fn cli_about() -> &'static str {
    match lang() {
        Lang::Ru => "Запускальщик и обновляльщик приложений, распространяемых по SMB-шарам",
        Lang::En => "Launcher-Updater: universal launcher and updater for SMB-deployed apps",
    }
}

pub fn cmd_init_about() -> &'static str {
    match lang() {
        Lang::Ru => "Первичная регистрация приложения: создать pusk.toml и развернуть на SMB",
        Lang::En => "Initialize an application: register in pusk.toml and deploy to SMB",
    }
}

pub fn cmd_init_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения",
        Lang::En => "Application name",
    }
}

pub fn cmd_init_file_help() -> &'static str {
    match lang() {
        Lang::Ru => "Путь к exe-файлу; запоминается как источник (по умолчанию: <pusk_dir>/<APP>/<APP>.exe)",
        Lang::En => "Path to exe; remembered as the source (default: <pusk_dir>/<APP>/<APP>.exe)",
    }
}

pub fn cmd_init_dir_help() -> &'static str {
    match lang() {
        Lang::Ru => "Путь к директории для деплоя; запоминается как источник (взаимоисключающе с --file)",
        Lang::En => "Path to directory to deploy; remembered as the source (mutually exclusive with --file)",
    }
}

pub fn cmd_init_smb_root_help() -> &'static str {
    match lang() {
        Lang::Ru => "Корневой каталог SMB (по умолчанию: папка с pusk.exe)",
        Lang::En => "Override smb_root (default: pusk.exe parent dir)",
    }
}

pub fn cmd_init_output_help() -> &'static str {
    match lang() {
        Lang::Ru => "Путь к pusk.toml (по умолчанию: <pusk_dir>/pusk.toml)",
        Lang::En => "Path to pusk.toml (default: <pusk_dir>/pusk.toml)",
    }
}

pub fn cmd_init_version_help() -> &'static str {
    match lang() {
        Lang::Ru => "Версия вручную (когда нет метаданных в PE)",
        Lang::En => "Manual version override (when PE has no metadata)",
    }
}

pub fn cmd_init_force_help() -> &'static str {
    match lang() {
        Lang::Ru => "Принудительная перезапись существующего приложения",
        Lang::En => "Force overwrite existing app config / redeploy same version",
    }
}

pub fn cmd_copy_help() -> &'static str {
    match lang() {
        Lang::Ru => "Копировать вместо перемещения (исходная папка сохраняется)",
        Lang::En => "Copy instead of move (keep source directory)",
    }
}

pub fn cmd_args_help() -> &'static str {
    match lang() {
        Lang::Ru => "Аргументы запуска, сохраняются в [apps.X].args (после '--')",
        Lang::En => "Launch arguments to persist in [apps.X].args (after '--')",
    }
}

pub fn cmd_launch_args_help() -> &'static str {
    match lang() {
        Lang::Ru => "Дополнительные аргументы для этого запуска, после сохранённых (после '--')",
        Lang::En => "Extra arguments for this run, appended after the configured ones (after '--')",
    }
}

pub fn cmd_launch_about() -> &'static str {
    match lang() {
        Lang::Ru => "Запустить приложение",
        Lang::En => "Launch an application",
    }
}

pub fn cmd_launch_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения",
        Lang::En => "Application name",
    }
}

pub fn cmd_version_help_long() -> &'static str {
    match lang() {
        Lang::Ru => "Версия (по умолчанию: текущая из конфига)",
        Lang::En => "Version (default: current from config)",
    }
}

pub fn cmd_daemon_about() -> &'static str {
    match lang() {
        Lang::Ru => "Фоновый режим: проверяет конфиг и загружает новые версии",
        Lang::En => "Run in the background: periodically checks config and prefetches",
    }
}

pub fn cmd_daemon_oneshot_help() -> &'static str {
    match lang() {
        Lang::Ru => "Один цикл проверки и выйти (для Scheduled Task)",
        Lang::En => "Run one check cycle and exit (for Scheduled Task)",
    }
}

pub fn cmd_daemon_register_about() -> &'static str {
    match lang() {
        Lang::Ru => "Зарегистрировать как Windows-сервис (автостарт, нужен admin)",
        Lang::En => "Register as Windows service",
    }
}

pub fn cmd_daemon_unregister_about() -> &'static str {
    match lang() {
        Lang::Ru => "Удалить Windows-сервис (нужен admin)",
        Lang::En => "Unregister Windows service",
    }
}

pub fn cmd_daemon_start_about() -> &'static str {
    match lang() {
        Lang::Ru => "Запустить сервис",
        Lang::En => "Start the service",
    }
}

pub fn cmd_daemon_stop_about() -> &'static str {
    match lang() {
        Lang::Ru => "Остановить сервис",
        Lang::En => "Stop the service",
    }
}

pub fn cmd_daemon_status_about() -> &'static str {
    match lang() {
        Lang::Ru => "Показать статус сервиса",
        Lang::En => "Show service status",
    }
}

pub fn cmd_schedule_about() -> &'static str {
    match lang() {
        Lang::Ru => "Управление запланированной задачей Windows (вместо службы)",
        Lang::En => "Manage Windows Scheduled Task (instead of a service)",
    }
}

pub fn cmd_schedule_install_about() -> &'static str {
    match lang() {
        Lang::Ru => "Создать задачу в шедулере (нужен admin, 1 раз)",
        Lang::En => "Create the scheduled task (admin required, once)",
    }
}

pub fn cmd_schedule_remove_about() -> &'static str {
    match lang() {
        Lang::Ru => "Удалить задачу из шедулера (нужен admin)",
        Lang::En => "Remove the scheduled task (admin required)",
    }
}

pub fn cmd_schedule_interval_help() -> &'static str {
    match lang() {
        Lang::Ru => "Интервал в минутах (по умолчанию: из pusk.toml или 5)",
        Lang::En => "Interval in minutes (default: from pusk.toml or 5)",
    }
}

pub fn cmd_schedule_status_about() -> &'static str {
    match lang() {
        Lang::Ru => "Показать статус запланированной задачи",
        Lang::En => "Show scheduled task status",
    }
}

pub fn cmd_prefetch_about() -> &'static str {
    match lang() {
        Lang::Ru => "Загрузить указанную версию в локальный кэш",
        Lang::En => "Prefetch a specific version into the local cache",
    }
}

pub fn cmd_info_about() -> &'static str {
    match lang() {
        Lang::Ru => "Показать информацию о приложениях и версиях",
        Lang::En => "Show application information and versions",
    }
}

pub fn cmd_info_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения (если не указано — показать все)",
        Lang::En => "Application name (omit to show all)",
    }
}

pub fn warn_smb_unavailable(err: &str) -> String {
    match lang() {
        Lang::Ru => format!("SMB недоступен: {}", err),
        Lang::En => format!("SMB unavailable: {}", err),
    }
}

pub fn cmd_deploy_about() -> &'static str {
    match lang() {
        Lang::Ru => "Развернуть новую версию зарегистрированного приложения",
        Lang::En => "Deploy a new version of a registered application",
    }
}

pub fn cmd_deploy_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения (должно быть зарегистрировано через init)",
        Lang::En => "Application name (must already be registered via init)",
    }
}

pub fn cmd_deploy_file_help() -> &'static str {
    match lang() {
        Lang::Ru => "Путь к новому exe; запоминается как источник (по умолчанию: сохранённый источник или <pusk_dir>/<app>/<app>.exe)",
        Lang::En => "Path to the new exe; remembered as the source (default: saved source or <pusk_dir>/<app>/<app>.exe)",
    }
}

pub fn cmd_deploy_dir_help() -> &'static str {
    match lang() {
        Lang::Ru => "Путь к директории для деплоя; запоминается как источник (взаимоисключающе с --file)",
        Lang::En => "Path to directory to deploy; remembered as the source (mutually exclusive with --file)",
    }
}

pub fn cmd_install_path_about() -> &'static str {
    match lang() {
        Lang::Ru => "Добавить директорию pusk.exe в пользовательский PATH",
        Lang::En => "Add pusk.exe directory to the user's PATH",
    }
}

pub fn cmd_remove_about() -> &'static str {
    match lang() {
        Lang::Ru => "Удалить приложение: файлы на SMB, кэш, запись в конфиге",
        Lang::En => "Remove application: deletes SMB files, cache, config entry",
    }
}

pub fn cmd_remove_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения (с --all — удалить все)",
        Lang::En => "Application name (omit with --all to remove all)",
    }
}

pub fn cmd_remove_all_help() -> &'static str {
    match lang() {
        Lang::Ru => "Удалить все приложения и их кэши",
        Lang::En => "Remove all applications and their caches",
    }
}

pub fn cmd_cache_about() -> &'static str {
    match lang() {
        Lang::Ru => "Управление локальным кэшем",
        Lang::En => "Manage local version cache",
    }
}

pub fn cmd_cache_clear_about() -> &'static str {
    match lang() {
        Lang::Ru => "Очистить кэш (все приложения или указанное)",
        Lang::En => "Clear cache (all apps or a specific one)",
    }
}

pub fn cmd_cache_clear_app_help() -> &'static str {
    match lang() {
        Lang::Ru => "Имя приложения (опционально; без аргумента очищается весь кэш)",
        Lang::En => "App name (optional; clears all cache when omitted)",
    }
}

pub fn msg_cache_cleared() -> String {
    match lang() {
        Lang::Ru => "Кэш очищен".to_string(),
        Lang::En => "Cache cleared".to_string(),
    }
}

pub fn msg_cache_cleared_app(app: &str) -> String {
    match lang() {
        Lang::Ru => format!("Кэш приложения '{}' очищен", app),
        Lang::En => format!("Cache for '{}' cleared", app),
    }
}

pub fn warn_cache_stale(app: &str, version: &str) -> String {
    match lang() {
        Lang::Ru => format!("Кэш '{}' v{} устарел — запуск с SMB (очистите: pusk cache clear {})", app, version, app),
        Lang::En => format!("Cache '{}' v{} is stale — launching from SMB (clear: pusk cache clear {})", app, version, app),
    }
}

// ── Launch progress / startup wait ───────────────────────────────────────────

pub fn cmd_launch_wait_help() -> &'static str {
    match lang() {
        Lang::Ru => "Дождаться появления окна приложения и показать прогресс запуска",
        Lang::En => "Wait for the application window and show launch progress",
    }
}

pub fn cmd_launch_no_wait_help() -> &'static str {
    match lang() {
        Lang::Ru => "Не ждать появления окна (переопределяет wait_for_start для этого запуска)",
        Lang::En => "Do not wait for the window (overrides wait_for_start for this run)",
    }
}

pub fn msg_preparing(app: &str, version: &str) -> String {
    match lang() {
        Lang::Ru => format!("Подготовка {app} v{version}…"),
        Lang::En => format!("Preparing {app} v{version}…"),
    }
}

pub fn msg_starting() -> &'static str {
    match lang() {
        Lang::Ru => "Запуск…",
        Lang::En => "Starting…",
    }
}

pub fn msg_starting_elapsed(seconds: u64) -> String {
    let unit = match lang() {
        Lang::Ru => "с",
        Lang::En => "s",
    };
    format!("{} {seconds}\u{00A0}{unit}", msg_starting())
}

pub fn warn_start_timeout(app: &str, seconds: u64) -> String {
    match lang() {
        Lang::Ru => format!(
            "'{app}' не показал окно за {seconds} с — процесс продолжает загружаться"
        ),
        Lang::En => format!(
            "'{app}' did not show a window within {seconds} s — the process is still loading"
        ),
    }
}

pub fn err_app_exited(app: &str, code: i32) -> String {
    match lang() {
        Lang::Ru => format!(
            "Приложение '{app}' завершилось с кодом {code} до появления окна.\nПодробности в логе pusk."
        ),
        Lang::En => format!(
            "Application '{app}' exited with code {code} before showing a window.\nSee the pusk log for details."
        ),
    }
}

pub fn ui_error_title() -> &'static str {
    match lang() {
        Lang::Ru => "pusk — ошибка",
        Lang::En => "pusk — error",
    }
}

pub fn ui_log_hint(log_dir: &str) -> String {
    match lang() {
        Lang::Ru => format!("Подробности в логе: {log_dir}"),
        Lang::En => format!("See the log for details: {log_dir}"),
    }
}
