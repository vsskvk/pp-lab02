use std::process::ExitCode;
use std::time::Duration;

use pp_lab::scenarios::{self, Implementation};

fn number<T: std::str::FromStr>(text: &str, name: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("аргумент {name}: ожидалось неотрицательное целое, получено {text:?}"))
}

fn implementation(text: &str) -> Result<Implementation, String> {
    match text {
        "mutex" => Ok(Implementation::Mutex),
        "spin" => Ok(Implementation::Spin),
        "std" => Ok(Implementation::Std),
        _ => Err(format!("ожидалось mutex, spin или std, получено {text:?}")),
    }
}

fn count(threads: &str, iterations: &str, kind: Implementation, bench: bool) -> Result<(), String> {
    let result = scenarios::mutex(kind, number(threads, "T")?, number(iterations, "N")?)
        .map_err(|error| error.to_string())?;
    let seconds = result.elapsed.as_secs_f64().max(1e-9);
    let scenarios::MutexResult {
        total,
        expected,
        max_inside,
        ..
    } = result;

    if bench {
        let ops_per_sec = total as f64 / seconds;
        println!(r#"{{"ops":{total},"seconds":{seconds},"ops_per_sec":{ops_per_sec}}}"#);
    } else {
        println!(
            r#"{{"total":{total},"expected":{expected},"max_inside":{max_inside},"seconds":{seconds}}}"#
        );
    }
    Ok(())
}

fn run(args: &[&str]) -> Result<(), String> {
    match args {
        ["info"] => println!(r#"{{"lab":2,"language":"Rust","waiting":"park/unpark"}}"#),
        ["mutex" | "stress", threads, iterations] => {
            count(threads, iterations, Implementation::Mutex, false)?;
        }
        ["mutex", threads, iterations, kind] => {
            count(threads, iterations, implementation(kind)?, false)?;
        }
        ["bench", kind, threads, iterations] => {
            count(threads, iterations, implementation(kind)?, true)?;
        }
        ["trylock"] => {
            let checks = scenarios::trylock().map_err(|error| error.to_string())?;
            println!(r#"{{"ok":true,"checks":{checks}}}"#);
        }
        ["rwlock", readers, writers, iterations] => {
            let scenarios::RwResult {
                reads,
                writes,
                expected_writes,
                max_readers,
                max_writers,
                violations,
            } = scenarios::rwlock(
                number(readers, "R")?,
                number(writers, "W")?,
                number(iterations, "N")?,
            )
            .map_err(|error| error.to_string())?;
            println!(
                r#"{{"reads":{reads},"writes":{writes},"expected_writes":{expected_writes},"max_readers":{max_readers},"max_writers":{max_writers},"violations":{violations}}}"#
            );
        }
        ["rw-parallel", readers, hold] => {
            let max_concurrent_readers = scenarios::rw_parallel(
                number(readers, "R")?,
                Duration::from_micros(number(hold, "hold_us")?),
            )
            .map_err(|error| error.to_string())?;
            println!(r#"{{"max_concurrent_readers":{max_concurrent_readers}}}"#);
        }
        ["rw-nostarve", readers, duration] => {
            let scenarios::NoStarveResult {
                writer_acquisitions,
                max_wait_ms,
                total_ms,
            } = scenarios::rw_nostarve(
                number(readers, "R")?,
                Duration::from_millis(number(duration, "duration_ms")?),
            )
            .map_err(|error| error.to_string())?;
            println!(
                r#"{{"writer_acquisitions":{writer_acquisitions},"max_wait_ms":{max_wait_ms},"total_ms":{total_ms}}}"#
            );
        }
        _ => {
            return Err("неизвестная команда или неверные аргументы\n\
                Использование:\n\
                harness info\n\
                harness mutex <T> <N> [mutex|spin|std]\n\
                harness trylock\n\
                harness rwlock <R> <W> <N>\n\
                harness rw-parallel <R> <hold_us>\n\
                harness rw-nostarve <R> <duration_ms>\n\
                harness stress <T> <N>\n\
                harness bench <mutex|spin|std> <T> <N>"
                .into());
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("ошибка: {error}");
            ExitCode::from(2)
        }
    }
}
