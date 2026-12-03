pub fn install_crypto_provider() {
    // ring에는 ML-KEM이 없고 두 공급자 기능이 함께 켜지면 기본 공급자를 직접 정해야 한다.
    // 업데이터가 ring을 설치하기 전에 aws-lc-rs를 기본으로 설치한다.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}
