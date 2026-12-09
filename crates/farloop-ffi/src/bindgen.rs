//! Generates the Swift and Kotlin bindings; see `build-ios.sh` and `build-android.sh`.

fn main() {
    uniffi::uniffi_bindgen_main()
}
