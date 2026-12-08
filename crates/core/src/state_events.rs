//! 상태 스냅샷의 생성 순서와 화면 전달 순서를 맞춘다.
use kaleidoscope_contract::{AppVersion, CoreEvent, ShellSnapshot};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub(crate) struct StateEvent {
    sequence: u64,
    event: Arc<CoreEvent>,
}

pub(crate) type Listener = Arc<dyn Fn(&CoreEvent) + Send + Sync>;

/// 구독자마다 마지막으로 실어 보낸 앱 정의를 기억해, 그대로면 상태 사건에서 뺀다.
/// 보내기 직전에 정하므로 합치거나 버린 사건이 있어도 구독자는 새 정의를 받는다.
pub(crate) fn without_repeated_versions(
    listener: Box<dyn Fn(&CoreEvent) + Send + Sync>,
) -> Listener {
    let sent = Mutex::new(None::<Arc<Vec<AppVersion>>>);
    Arc::new(move |event: &CoreEvent| {
        let CoreEvent::StateChanged {
            snapshot, sequence, ..
        } = event
        else {
            return listener(event);
        };
        let versions = &snapshot.shared.app_versions;
        let previous = sent.lock().unwrap().replace(Arc::clone(versions));
        if !previous.is_some_and(|previous| Arc::ptr_eq(&previous, versions)) {
            return listener(event);
        }
        let mut snapshot = snapshot.clone();
        snapshot.shared.app_versions = Default::default();
        listener(&CoreEvent::StateChanged {
            snapshot,
            sequence: *sequence,
            app_versions_unchanged: true,
        })
    })
}

#[derive(Default)]
pub(crate) struct StateEvents {
    sequence: AtomicU64,
    delivery: Mutex<Delivery>,
}

#[derive(Default)]
struct Delivery {
    newest: u64,
    active: bool,
    pending: VecDeque<PendingEvent>,
}

enum PendingEvent {
    State(StateEvent),
    Open(CoreEvent),
}

impl StateEvents {
    // 반드시 상태 잠금을 잡은 채 호출해 스냅샷 생성 순서를 보존한다.
    pub(crate) fn prepare(&self, snapshot: ShellSnapshot) -> StateEvent {
        let sequence = self.sequence.fetch_add(1, Ordering::Relaxed) + 1;
        StateEvent {
            sequence,
            event: Arc::new(CoreEvent::StateChanged {
                snapshot,
                sequence,
                app_versions_unchanged: false,
            }),
        }
    }

    pub(crate) fn sequence(&self) -> u64 {
        self.sequence.load(Ordering::Relaxed)
    }

    pub(crate) fn newest(&self) -> u64 {
        self.delivery.lock().unwrap().newest
    }

    pub(crate) fn deliver(&self, event: &StateEvent, mut notify: impl FnMut(&CoreEvent)) {
        let mut delivery = self.delivery.lock().unwrap();
        if event.sequence <= delivery.newest {
            return;
        }
        delivery.newest = event.sequence;
        if delivery.active {
            if matches!(delivery.pending.back(), Some(PendingEvent::State(_))) {
                delivery.pending.pop_back();
            }
            delivery
                .pending
                .push_back(PendingEvent::State(event.clone()));
            return;
        }
        delivery.active = true;
        drop(delivery);
        notify(&event.event);
        self.drain(&mut notify);
    }

    pub(crate) fn deliver_open(&self, event: &CoreEvent, mut notify: impl FnMut(&CoreEvent)) {
        let mut delivery = self.delivery.lock().unwrap();
        if delivery.active {
            delivery
                .pending
                .push_back(PendingEvent::Open(event.clone()));
            return;
        }
        delivery.active = true;
        drop(delivery);
        notify(event);
        self.drain(&mut notify);
    }

    fn drain(&self, notify: &mut impl FnMut(&CoreEvent)) {
        loop {
            let mut delivery = self.delivery.lock().unwrap();
            let event = match delivery.pending.pop_front() {
                Some(event) => event,
                None => {
                    delivery.active = false;
                    return;
                }
            };
            drop(delivery);
            match event {
                PendingEvent::State(event) => notify(&event.event),
                PendingEvent::Open(event) => notify(&event),
            };
        }
    }
}
