# Homebrew cask for MarsMelo. Lives in a tap repo named aceadones/homebrew-marsmelo
# (Casks/marsmelo.rb). Update `version` and both sha256 values for every stable release;
# scripts/ can print them from SHA256SUMS. Install: brew install --cask aceadones/marsmelo/marsmelo
cask "marsmelo" do
  arch arm: "arm64", intel: "x86_64"

  version "0.1.0"
  sha256 arm:   "REPLACE_WITH_ARM64_DMG_SHA256",
         intel: "REPLACE_WITH_X86_64_DMG_SHA256"

  url "https://github.com/aceadones/marsmelo/releases/download/v#{version}/Marsmelo-v#{version}-macos-#{arch}.dmg"
  name "MarsMelo"
  desc "Open-source Mac app that uses your Mac for you, by voice or text"
  homepage "https://nextlayerlabs.pages.dev/marsmelo/"

  depends_on macos: ">= :ventura"

  app "Marsmelo.app"

  # The app is not signed with a paid Apple ID, so clear the download quarantine flag;
  # otherwise macOS asks for Privacy & Security -> Open Anyway on first launch.
  postflight do
    system_command "/usr/bin/xattr",
                   args: ["-dr", "com.apple.quarantine", "#{appdir}/Marsmelo.app"],
                   must_succeed: false
  end

  zap trash: [
    "~/Library/Application Support/app.marsmelo.desktop",
    "~/Library/Caches/app.marsmelo.desktop",
    "~/Library/Preferences/app.marsmelo.desktop.plist",
  ]
end
