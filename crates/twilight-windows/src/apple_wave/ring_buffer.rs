//! Direct Rust port of `apple-like-waves/web/packages/core/src/ring-buffer.ts`.

/// Fixed-capacity FIFO sample ring matching the reference `RingBuffer`.
#[derive(Debug, Clone)]
pub struct RingBuffer {
    buffer: Vec<f32>,
    write_index: usize,
    filled: usize,
}

impl RingBuffer {
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            buffer: vec![0.0; capacity],
            write_index: 0,
            filled: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.buffer.len()
    }

    pub fn len(&self) -> usize {
        self.filled
    }

    pub fn is_empty(&self) -> bool {
        self.filled == 0
    }

    pub fn reset(&mut self) {
        self.buffer.fill(0.0);
        self.write_index = 0;
        self.filled = 0;
    }

    /// Appends samples. When the incoming slice is at least as large as the
    /// ring it replaces the entire buffer with its newest `capacity` samples,
    /// exactly like `RingBuffer.push`.
    pub fn push(&mut self, samples: &[f32]) {
        if samples.is_empty() {
            return;
        }
        let capacity = self.buffer.len();
        if samples.len() >= capacity {
            let start = samples.len() - capacity;
            for (index, value) in samples[start..].iter().enumerate() {
                self.buffer[index] = if value.is_finite() { *value } else { 0.0 };
            }
            self.write_index = 0;
            self.filled = capacity;
            return;
        }
        let mut tail = self.write_index;
        for &value in samples {
            self.buffer[tail] = if value.is_finite() { value } else { 0.0 };
            tail = (tail + 1) % capacity;
            self.filled = (self.filled + 1).min(capacity);
        }
        self.write_index = tail;
    }

    /// Copies the newest `len` samples into `out`, zero-padding the front when
    /// the ring has not filled yet. `out.len()` must not exceed capacity.
    pub fn latest_into(&self, out: &mut [f32]) -> bool {
        let requested = out.len();
        let capacity = self.buffer.len();
        if requested > capacity {
            return false;
        }
        if requested == 0 {
            return true;
        }
        if self.filled < requested {
            let missing = requested - self.filled;
            out[..missing].fill(0.0);
            out[missing..].copy_from_slice(&self.buffer[..self.filled]);
            return true;
        }
        let start = (self.write_index + capacity - requested) % capacity;
        for (index, slot) in out.iter_mut().enumerate() {
            *slot = self.buffer[(start + index) % capacity];
        }
        true
    }

    pub fn copy_latest(&self, out: &mut [f32]) -> bool {
        self.latest_into(out)
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_reference_rotation_and_zero_padding() {
        let mut ring = RingBuffer::new(4);
        ring.push(&[1.0, 2.0]);
        let mut out = [9.0; 4];
        assert!(ring.latest_into(&mut out));
        assert_eq!(out, [0.0, 0.0, 1.0, 2.0]);

        ring.push(&[3.0, 4.0, 5.0]);
        assert!(ring.latest_into(&mut out));
        assert_eq!(out, [2.0, 3.0, 4.0, 5.0]);

        ring.push(&[10.0, 11.0, 12.0, 13.0, 14.0]);
        assert!(ring.latest_into(&mut out));
        assert_eq!(out, [11.0, 12.0, 13.0, 14.0]);
    }
}
