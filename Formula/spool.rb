class Spool < Formula
  desc "Private console for a Bambu Lab 3D printer: no account, no cloud"
  homepage "https://github.com/BeeGass/spool"
  # Without this it would take the 64 of the processor's name for the version.
  version "0.1.1"
  license "MIT"

  # It makes the pictures for the alerts, and can be left out with --without-ffmpeg. On an Intel Mac Homebrew
  # would have to compile it.
  depends_on "ffmpeg" => :recommended

  on_macos do
    on_arm do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.1/spool-0.1.1-macos-aarch64.tar.gz"
      sha256 "f2b11d8a2e366b9f6612526062b4a62663ce649bdaa31ea1f006a7d145c5acd3"
    end
    on_intel do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.1/spool-0.1.1-macos-x86_64.tar.gz"
      sha256 "b6a8c97b53c46f4beaf4f11393312c922002a0ae4d99b2a9e28428cbd3091da1"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.1/spool-0.1.1-linux-aarch64.tar.gz"
      sha256 "65889f3c61ee6b196a4f905c8aebd5279c7ef718c37e885e066c8208729816c0"
    end
    on_intel do
      url "https://github.com/BeeGass/spool/releases/download/v0.1.1/spool-0.1.1-linux-x86_64.tar.gz"
      sha256 "99b1b6b65d6abb6414cad2109d95915a6a1992d8c8cde0cbffededfc2d6f7ea1"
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
