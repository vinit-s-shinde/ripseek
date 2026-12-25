class Ripseek < Formula
  desc "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing CLI for developers and AI agents"
  homepage "https://ripseek.netlify.app"
  version "1.4.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.4.0/ripseek-aarch64-apple-darwin.tar.gz"
      sha256 "2f55d1c933776c8b44eec19265555a0557e8a3aa08616fd9ae5699836a0e6a78"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.4.0/ripseek-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "893d8a897ad3b87d525993de213e65d7b606f5e991467c730f87ed5caecdee32"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ripseek --version")
  end
end
