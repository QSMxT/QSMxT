//! The order of a scan's echoes: the files' echo numbers when the echoes are processed in order
//! of echo time, and the acquisitions they came from (QSMxT#631).

use super::ScanFacts;

impl ScanFacts {
    /// The number outputs and messages give the `e`th echo processed (1-based): its file's echo
    /// number when the echoes were reordered ([`ScanFacts::echo_numbers`]), else `e`.
    pub fn echo_number(&self, e: usize) -> usize {
        e.checked_sub(1).and_then(|i| self.echo_numbers.get(i)).map_or(e, |&n| n as usize)
    }

    /// Whether the echoes are processed in another order than their numbers'.
    pub fn echoes_reordered(&self) -> bool {
        !self.echo_numbers.is_empty()
    }

    /// The acquisitions the echoes came from, each as the 0-based places of its echoes in the
    /// order they are processed: in the order of the echoes' numbers, each run of increasing echo
    /// times is one acquisition (two interleaved acquisitions are numbered one after the other,
    /// QSMxT#631). One acquisition of every echo when the echoes are in the order of their
    /// numbers.
    pub fn acquisitions(&self) -> Vec<Vec<usize>> {
        if !self.echoes_reordered() {
            return vec![(0..self.n_echoes).collect()];
        }
        let mut by_number: Vec<usize> = (0..self.echo_numbers.len()).collect();
        by_number.sort_by_key(|&i| self.echo_numbers[i]);
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for i in by_number {
            match groups.last_mut() {
                Some(g) if g.last().is_some_and(|&j| self.echo_times[j] < self.echo_times[i]) => g.push(i),
                _ => groups.push(vec![i]),
            }
        }
        for g in groups.iter_mut() {
            g.sort_unstable();
        }
        groups.sort_by_key(|g| g[0]);
        groups
    }
}
