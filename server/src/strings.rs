// Подмножество строк Python STRINGS, нужное headless-ядру: ответы клиенту
// (power/kill/exec) и названия потоков CPU в телеметрии. GUI-строки не нужны.

pub struct Strings {
    pub exec_timeout: &'static str,
    pub power_shutdown_msg: &'static str,
    pub power_restart_msg: &'static str,
    pub power_lock_msg: &'static str,
    pub power_cancelled_msg: &'static str,
    pub power_unknown: &'static str,
    pub shutdown_comment: &'static str,
    pub restart_comment: &'static str,
    pub kill_invalid_pid: &'static str,
    pub kill_system_pid: &'static str,
    pub kill_self: &'static str,
    pub kill_done_fallback: &'static str,
    pub kill_error_fallback: &'static str,
    pub kill_timeout: &'static str,
    pub media_done: &'static str,
    pub media_volume_set: &'static str,
    pub media_unknown: &'static str,
    pub media_level_invalid: &'static str,
    pub media_volume_failed: &'static str,
    pub thread_name: &'static str,
}

const RU: Strings = Strings {
    exec_timeout: "Превышено время ожидания ({timeout} сек)",
    power_shutdown_msg: "ПК выключится через 5 секунд",
    power_restart_msg: "ПК перезагрузится через 5 секунд",
    power_lock_msg: "ПК заблокирован",
    power_cancelled_msg: "Выключение/перезагрузка отменена",
    power_unknown: "Неизвестное действие: {action}",
    shutdown_comment: "DashOne: выключение по запросу с телефона",
    restart_comment: "DashOne: перезагрузка по запросу с телефона",
    kill_invalid_pid: "Некорректный PID процесса",
    kill_system_pid: "Нельзя завершить системный процесс (PID {pid})",
    kill_self: "Нельзя завершить сам сервер DashOne",
    kill_done_fallback: "Процесс (PID {pid}) завершен",
    kill_error_fallback: "Ошибка завершения (код {code})",
    kill_timeout: "Таймаут завершения процесса PID {pid}",
    media_done: "Действие мультимедиа выполнено",
    media_volume_set: "Громкость: {level}%",
    media_unknown: "Неизвестное действие: {action}",
    media_level_invalid: "Уровень громкости должен быть числом от 0 до 100",
    media_volume_failed: "Не удалось изменить громкость: аудиоустройство недоступно",
    thread_name: "Поток {n}",
};

const EN: Strings = Strings {
    exec_timeout: "Timed out after {timeout} s",
    power_shutdown_msg: "PC will shut down in 5 seconds",
    power_restart_msg: "PC will restart in 5 seconds",
    power_lock_msg: "PC locked",
    power_cancelled_msg: "Shutdown/restart cancelled",
    power_unknown: "Unknown action: {action}",
    shutdown_comment: "DashOne: shutdown requested from phone",
    restart_comment: "DashOne: restart requested from phone",
    kill_invalid_pid: "Invalid process PID",
    kill_system_pid: "Cannot end a system process (PID {pid})",
    kill_self: "Cannot end the DashOne server itself",
    kill_done_fallback: "Process (PID {pid}) ended",
    kill_error_fallback: "Failed to end process (code {code})",
    kill_timeout: "Timed out ending process PID {pid}",
    media_done: "Media action done",
    media_volume_set: "Volume: {level}%",
    media_unknown: "Unknown action: {action}",
    media_level_invalid: "Volume level must be a number from 0 to 100",
    media_volume_failed: "Failed to change volume: audio device unavailable",
    thread_name: "Thread {n}",
};

pub fn strings(lang: &str) -> &'static Strings {
    if lang == "ru" {
        &RU
    } else {
        &EN
    }
}

pub fn fmt(tpl: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = tpl.to_string();
    for (k, v) in pairs {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}
