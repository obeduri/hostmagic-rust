fn main() {
    #[cfg(windows)]
    {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/icons/hostmagic.ico");
        let _ = res.compile();
    }
}
