//! Un stream de audio muere si se desconecta su dispositivo: se suelta y se reabre hasta que vuelva.

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

#[derive(Default)]
struct State {
    closed: bool,
    error: Option<String>,
}

/// Aviso entre el callback de error del stream, quien lo cierra y el hilo que lo mantiene vivo.
#[derive(Default)]
pub struct StreamSignal {
    state: Mutex<State>,
    cv: Condvar,
}

impl StreamSignal {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn fail(&self, error: String) {
        self.lock().error = Some(error);
        self.cv.notify_all();
    }

    pub fn close(&self) {
        self.lock().closed = true;
        self.cv.notify_all();
    }

    /// Espera un error (`Some`) o el cierre (`None`).
    fn wait(&self) -> Option<String> {
        let mut state = self
            .cv
            .wait_while(self.lock(), |s| !s.closed && s.error.is_none())
            .unwrap_or_else(|e| e.into_inner());
        if state.closed {
            None
        } else {
            state.error.take()
        }
    }

    /// Pausa entre reintentos; `true` si mientras tanto se pidió cerrar.
    fn closed_within(&self, pause: Duration) -> bool {
        let (mut state, _) = self
            .cv
            .wait_timeout_while(self.lock(), pause, |s| !s.closed)
            .unwrap_or_else(|e| e.into_inner());
        // Un error del stream ya soltado no cuenta para el que se va a abrir
        state.error = None;
        state.closed
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StreamEvent {
    Lost(String),
    Recovered,
}

/// Mantiene vivo el stream `first` hasta el cierre, reabriéndolo con `open` cuando falla.
pub fn supervise<S>(
    signal: &StreamSignal,
    first: S,
    retry: Duration,
    mut open: impl FnMut() -> Result<S, String>,
    mut notify: impl FnMut(StreamEvent),
) {
    let mut stream = first;
    while let Some(error) = signal.wait() {
        drop(stream);
        notify(StreamEvent::Lost(error));
        stream = loop {
            if signal.closed_within(retry) {
                return;
            }
            if let Ok(new) = open() {
                break new;
            }
        };
        notify(StreamEvent::Recovered);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn test_reopens_after_failure_and_stops_on_close() {
        let signal = Arc::new(StreamSignal::default());
        signal.fail("desconectado".to_string());
        let mut attempts = 0;
        let mut events = Vec::new();
        let closer = signal.clone();
        supervise(
            &signal,
            0,
            Duration::from_millis(1),
            || {
                attempts += 1;
                if attempts < 3 {
                    Err("todavía no".to_string())
                } else {
                    Ok(attempts)
                }
            },
            |event| {
                if event == StreamEvent::Recovered {
                    closer.close();
                }
                events.push(event);
            },
        );
        assert_eq!(attempts, 3);
        assert_eq!(
            events,
            vec![StreamEvent::Lost("desconectado".to_string()), StreamEvent::Recovered]
        );
    }

    #[test]
    fn test_close_interrupts_retries() {
        let signal = Arc::new(StreamSignal::default());
        signal.fail("x".to_string());
        let closer = signal.clone();
        supervise(
            &signal,
            (),
            Duration::from_millis(1),
            || {
                closer.close();
                Err("sigue sin estar".to_string())
            },
            |_| {},
        );
    }
}
