//! ECHeeweb placeholder binary. It prints its name and version and nothing more.

fn main() {
    println!("echeeweb {}", env!("CARGO_PKG_VERSION"));
}
