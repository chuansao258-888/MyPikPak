use tokio::sync::watch;

pub fn wire_power<F>(
    mut signal: watch::Receiver<bool>,
    on_active_changed: F,
) -> crate::platform::tasks::TaskHandle<()>
where
    F: Fn(bool) + Send + Sync + 'static,
{
    crate::platform::tasks::registry().spawn(
        "wiring.power_observer",
        crate::platform::tasks::TaskScope::Global,
        async move {
            let mut previous = None;
            loop {
                let active = *signal.borrow_and_update();
                if previous != Some(active) {
                    on_active_changed(active);
                    previous = Some(active);
                }
                if signal.changed().await.is_err() {
                    if previous != Some(false) {
                        on_active_changed(false);
                    }
                    break;
                }
            }
        },
    )
}
