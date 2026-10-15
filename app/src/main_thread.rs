//! The phone service lives on the main thread, because IOBluetooth objects
//! must be used from the run loop that created them. Everything else reaches
//! it through the main dispatch queue, which also guarantees that IOBluetooth
//! callbacks never re-enter the service while it is busy.

use std::cell::RefCell;
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};

use crate::service::PhoneService;

thread_local! {
    static SERVICE: RefCell<Option<PhoneService>> = const { RefCell::new(None) };
}

pub fn install(service: PhoneService) {
    SERVICE.with(|cell| *cell.borrow_mut() = Some(service));
}

pub fn take() -> Option<PhoneService> {
    SERVICE.with(|cell| cell.borrow_mut().take())
}

/// Runs `work` on the main thread after the work already queued there.
pub fn post(work: impl FnOnce(&mut PhoneService) + Send + 'static) {
    DispatchQueue::main().exec_async(move || with_service(work));
}

/// Runs `work` on the main thread once `delay` has passed.
pub fn after(delay: Duration, work: impl FnOnce(&mut PhoneService) + Send + 'static) {
    let Ok(when) = DispatchTime::try_from(delay) else {
        log::error!("logName=timerOutOfRange, delayMs={}", delay.as_millis());
        return;
    };
    if let Err(error) = DispatchQueue::main().after(when, move || with_service(work)) {
        log::error!("logName=timerScheduleFailed, error={error:?}");
    }
}

/// Runs `work` on the main thread and hands its result back to async code.
pub async fn call<R: Send + 'static>(
    work: impl FnOnce(&mut PhoneService) -> R + Send + 'static,
) -> Result<R, String> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    DispatchQueue::main().exec_async(move || {
        let result = SERVICE.with(|cell| cell.borrow_mut().as_mut().map(work));
        if sender.send(result).is_err() {
            log::debug!("logName=commandCallerGone");
        }
    });
    receiver
        .await
        .map_err(|_| "The main thread dropped the request.".to_owned())?
        .ok_or_else(|| "The phone service isn't running.".to_owned())
}

fn with_service(work: impl FnOnce(&mut PhoneService)) {
    SERVICE.with(|cell| match cell.try_borrow_mut() {
        Ok(mut service) => match service.as_mut() {
            Some(service) => work(service),
            None => log::warn!("logName=serviceNotRunning"),
        },
        Err(_) => log::error!("logName=serviceReentered"),
    });
}
