class Ripseek < Formula
  desc "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing CLI for developers and AI agents"
  homepage "https://ripseek.netlify.app"
  version "1.5.0"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.5.0/ripseek-aarch64-apple-darwin.tar.gz"
      sha256 "2899d0df7b131a819f5d155ebcbbaf1e9e3dbb346479b426bd802d5aa3a0f0da"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.5.0/ripseek-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "a05fed8c1372a01cd6cc96b7f8a8ce338dac2c5ac9e810e5e434757325027a63"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ripseek --version")
  end
end
