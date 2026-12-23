class Ripseek < Formula
  desc "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing CLI for developers and AI agents"
  homepage "https://ripseek.netlify.app"
  version "1.2.1"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.2.1/ripseek-aarch64-apple-darwin.tar.gz"
      sha256 "eabbca494be4eda0c29abd4c779913691fff4bea31b4957cfcd30ad68cdc4b89"
    end
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.2.1/ripseek-x86_64-apple-darwin.tar.gz"
      sha256 "43db3f22f54c50bb53b8efcf3cb9f9fa86deaaded778a693c4a289fc40d95379"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.2.1/ripseek-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ab2904a264a6d97d94d857a1751e7f7091c6c1010cf943012f2b75bf2453fdd8"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ripseek --version")
  end
end
