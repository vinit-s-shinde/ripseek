class Ripseek < Formula
  desc "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing CLI for developers and AI agents"
  homepage "https://ripseek.netlify.app"
  version "1.3.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.3.0/ripseek-aarch64-apple-darwin.tar.gz"
      sha256 "91afa554b334342fa9d1aa3618b6e2584f1f9faad9e10cf7633e58fc00a2ff7d"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.3.0/ripseek-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "1117bed7f0c28c5f3714cad5e28142b5fb842293149c3f3b17d7d4864806d986"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ripseek --version")
  end
end
