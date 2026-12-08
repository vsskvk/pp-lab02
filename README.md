# Лабораторная работа № 2. Мьютекс и RW-блокировка с нуля

Спинлок TTAS со случайной экспоненциальной задержкой, мьютекс с тремя
состояниями и `park/unpark`, RW-блокировка с приоритетом писателя.
Блокировки владеют данными и освобождаются при уничтожении guard.
Сравнение со стандартным мьютексом приведено в [отчёте](REPORT.md).

## Сборка и тесты

Rust 1.85+ (edition 2024).

```sh
cargo build --release
cargo test --release
```

```sh
docker build -t pp-lab02 .
docker run --rm pp-lab02 info
```

## Команды harness

```text
info
mutex <T> <N> [mutex|spin|std]
trylock
rwlock <R> <W> <N>
rw-parallel <R> <hold_us>
rw-nostarve <R> <duration_ms>
stress <T> <N>
bench <mutex|spin|std> <T> <N>
```
