class Ripseek < Formula
  desc "Blazing-fast file, symbol, and Tree-sitter AST search & structural editing CLI for developers and AI agents"
  homepage "https://ripseek.netlify.app"
  version "1.2.2"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.2.2/ripseek-aarch64-apple-darwin.tar.gz"
      sha256 "71bda7a8c961e97358f8eb3e4ef5eb6437d918195ca2126bfb68e7197e3075f7"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/vinit-s-shinde/ripseek/releases/download/v1.2.2/ripseek-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "9408f85094463b9bcd709893e9ce45a003306ed8e20a0353006ab595d077247c"
    end
  end

  def install
    bin.install "ripseek"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/ripseek --version")
  end
end
