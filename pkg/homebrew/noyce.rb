# Homebrew formula for Noyce — https://noyce.dev
# This formula targets the CLI binary for macOS (Intel + Apple Silicon).
#
# IMPORTANT: This is a pre-release stub. Do not publish until:
#   1. A signed v1.0 release tarball is available at noyce.dev/downloads.
#   2. Real SHA-256 checksums are substituted below.
#   3. macOS builds are verified on both x86_64 and arm64 hardware.
#   4. Release inputs use the Apache-2.0 LICENSE.
#
# Hosting: https://github.com/NoyceDev/homebrew-tap
# Install (future): brew install noycedev/tap/noyce

class Noyce < Formula
  desc "Noyce, the open-source Agentic Development Environment"
  homepage "https://noyce.dev"
  version "PLACEHOLDER"
  license "Apache-2.0"

  on_macos do
    on_intel do
      url "https://github.com/NoyceDev/noyce/releases/download/v#{version}/noyce-v#{version}-darwin-x86_64.tar.gz"
      sha256 "PLACEHOLDER_SHA256_DARWIN_X86_64"
    end
    on_arm do
      url "https://github.com/NoyceDev/noyce/releases/download/v#{version}/noyce-v#{version}-darwin-aarch64.tar.gz"
      sha256 "PLACEHOLDER_SHA256_DARWIN_AARCH64"
    end
  end

  def install
    bin.install "noyce"
  end

  test do
    system bin/"noyce", "--version"
  end
end
