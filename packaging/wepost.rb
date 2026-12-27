cask "wepost" do
  arch arm: "arm64", intel: "x64"

  version "3.1.0"
  # Updated automatically by .github/workflows/release.yml from SHA256SUMS.txt
  sha256 arm:   "REPLACE_WITH_ARM64_DMG_SHA256_AT_RELEASE",
         intel: "REPLACE_WITH_X64_DMG_SHA256_AT_RELEASE"

  url "https://github.com/MikoYeah/WePost/releases/download/v#{version}/WePost-#{version}-macos-#{arch}.dmg"
  name "WePost"
  desc "High-performance GPU-accelerated native API client built with Pure Rust + GPUI"
  homepage "https://github.com/MikoYeah/WePost"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "WePost.app"

  zap trash: [
    "~/Library/Application Support/com.wepost.gpui",
    "~/Library/Application Support/WePost",
  ]
end
