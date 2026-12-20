#[artic_macros::main]
const async unsafe extern "C" fn app<T>(value: T) {}

#[artic_macros::main]
unsafe extern "C" fn variadic(_: ...) {}

fn main() {}
