//! The outcome of distributing systems over pages
//! (lily/page-spacing-result.cc, lily/include/page-spacing-result.hh).

// `System_count_status` is a bitfield: one status represents the system
// count of several pages, and it could be that one page has too many
// systems while another has too few.
pub const SYSTEM_COUNT_OK: i32 = 0;
pub const SYSTEM_COUNT_TOO_MANY: i32 = 1;
pub const SYSTEM_COUNT_TOO_FEW: i32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct PageSpacingResult {
    pub systems_per_page: Vec<usize>,
    pub force: Vec<f64>,
    pub penalty: f64,
    pub demerits: f64,
    pub system_count_status: i32,
}

impl Default for PageSpacingResult {
    fn default() -> PageSpacingResult {
        PageSpacingResult::new()
    }
}

/// `printf ("%lf")`.
fn lf(x: f64) -> String {
    if x.is_nan() { (if x.is_sign_negative() { "-nan" } else { "nan" }).to_owned() } else { format!("{x:.6}") }
}

impl PageSpacingResult {
    pub fn new() -> PageSpacingResult {
        PageSpacingResult {
            systems_per_page: Vec::new(),
            force: Vec::new(),
            penalty: 0.0,
            demerits: f64::INFINITY,
            system_count_status: SYSTEM_COUNT_OK,
        }
    }

    pub fn page_count(&self) -> usize {
        self.systems_per_page.len()
    }

    /// The mean of the page forces; NaN if there are no pages.
    pub fn average_force(&self) -> f64 {
        let mut average_force = 0.0;
        for force in &self.force[..self.page_count()] {
            average_force += force;
        }

        average_force /= self.page_count() as f64;
        average_force
    }

    pub fn print(&self) {
        println!("penalty {}, demerits {}", lf(self.penalty), lf(self.demerits));
        for i in 0..self.page_count() {
            println!(" {}:  #sys={}, force={}", i as i32, self.systems_per_page[i] as i32, lf(self.force[i]));
        }
    }
}

pub(crate) fn init() {}

#[cfg(test)]
mod tests {
    use super::PageSpacingResult;

    #[test]
    fn average_force() {
        let mut res = PageSpacingResult::new();
        assert!(res.average_force().is_nan());
        assert_eq!((res.penalty, res.demerits, res.system_count_status), (0.0, f64::INFINITY, 0));
        res.systems_per_page = vec![3, 2, 1];
        res.force = vec![1.0, -2.5, 3.0];
        assert_eq!(res.page_count(), 3);
        assert_eq!(res.average_force(), 0.5);
    }
}
