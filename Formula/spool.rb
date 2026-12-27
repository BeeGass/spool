class Spool < Formula
  desc "Private console for a Bambu Lab 3D printer: no account, no cloud"
  homepage "https://github.com/BeeGass/spool"
  # Without this it would take the 64 of the processor's name for the version.
  version "0.1.0"
  license "MIT"

  # It makes the pictures for the alerts, and can be left out with --without-ffmpeg. On an Intel Mac Homebrew
  # would have to compile it.
  depends_on "ffmpeg" => :recommended

  on_macos do
    on_arm do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.0/spool-0.1.0-macos-aarch64.tar.gz"
      sha256 "e1cfb2dac2fb5e4f6c66f0a0777fc0345b6a597245f7e791cee4921857170c1d"
    end
    on_intel do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.0/spool-0.1.0-macos-x86_64.tar.gz"
      sha256 "e13d546553f5ffb8aabf0d98cceeeda642c9715889d35690b4acf83ae71f5c74"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.0/spool-0.1.0-linux-aarch64.tar.gz"
      sha256 "84a0f271fc806c340d065f8ac2db5a18ea84ae10781e21190f7764c8d5d01809"
    end
    on_intel do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.0/spool-0.1.0-linux-x86_64.tar.gz"
      sha256 "014f16fb791a9b6616dbda705b35f56d888bcce55e64c3a98d4f7378e760d214"
    end
  end

  def install
    # The app and the program for the live picture are found next to the program itself. The guard needs systemd
    # and root, so on Linux it comes with the packages.
    bin.install "bin/spool"
    (lib/"spool").install "lib/spool/go2rtc"
    pkgshare.install Dir["share/spool/*"]
    doc.install "share/doc/spool/README.txt"
    prefix.install Dir["share/licenses/spool/*"]
  end

  service do
    run [opt_bin/"spool"]
    keep_alive true
    environment_variables PATH: std_service_path_env
    log_path var/"log/spool.log"
    error_log_path var/"log/spool.log"
  end

  def caveats
    <<~EOS
      Try it with a printer made of software:
        spool try --open

      Run it now and whenever you log in. The app is at http://127.0.0.1:8092 then:
        brew services start spool
    EOS
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/spool --version")
    port = free_port
    try = spawn bin/"spool", "try", "--port", port.to_s
    begin
      sleep 5
      assert_match "<title>", shell_output("curl --fail --silent http://127.0.0.1:#{port}/")
    ensure
      Process.kill("TERM", try)
      Process.wait(try)
    end
  end
end
