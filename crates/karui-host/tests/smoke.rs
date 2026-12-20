use karui_host::{EXIT_NO_GPU, gpu_error_message};

#[test]
fn gpu_message_names_the_problem() {
    let message = gpu_error_message("No GPU adapters found");
    assert!(message.contains("needs a working GPU"), "{message}");
    assert!(message.contains("No GPU adapters found"), "{message}");
    assert_eq!(EXIT_NO_GPU, 3);
}
