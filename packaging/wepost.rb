cask "wepost" do
  version "0.3.2"
  sha256 :no_check

  url "https://github.com/MikoYeah/WePost/releases/download/v#{version}/WePost_#{version}_aarch64.dmg"
  name "WePost"
  desc "High-performance GPU-accelerated native API client built with Pure Rust + GPUI"
  homepage "https://github.com/MikoYeah/WePost"

  app "WePost.app"

  zap trash: [
    "~/Library/Application Support/com.wepost.gpui",
  ]
end
