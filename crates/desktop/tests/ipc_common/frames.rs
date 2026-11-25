use super::*;

pub struct Frames {
    pub receiver: mpsc::UnboundedReceiver<(String, u32, usize, Value)>,
    pub buffered: VecDeque<(String, u32, usize, Value)>,
}

impl Frames {
    pub fn try_recv(&mut self) -> Result<(String, u32, usize, Value), mpsc::error::TryRecvError> {
        self.buffered
            .pop_front()
            .map_or_else(|| self.receiver.try_recv(), Ok)
    }
}

pub async fn frame(frames: &mut Frames, callback: u32) -> (String, usize, Value) {
    loop {
        let next = frames
            .buffered
            .iter()
            .position(|(_, id, _, _)| *id == callback);
        let (label, id, index, value) = if let Some(position) = next {
            frames.buffered.remove(position).unwrap()
        } else {
            frames.receiver.recv().await.unwrap()
        };
        if id == callback {
            return (label, index, value);
        }
        frames.buffered.push_back((label, id, index, value));
    }
}

pub fn channel(id: u32) -> String {
    format!("__CHANNEL__:{id}")
}
