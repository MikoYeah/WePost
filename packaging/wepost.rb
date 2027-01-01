cask "wepost" do
  arch arm: "arm64", intel: "x64"

  version "3.2.3"
  sha256 arm:   "7434d932bbb4ea861381fa2032e2cb81f6d47bb26c9be0900c6c3e65a8b54196",
         intel: "b02f1691ce65b146422f70688e56364d8e0ee028c68538b0f2f4291f44dc154a"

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
