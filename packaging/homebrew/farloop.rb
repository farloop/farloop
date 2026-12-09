# The Homebrew cask for Farloop. At each release: set `version`, set `sha256` to the
# checksum release.sh prints for the disk image, and copy this file into the tap
# (a repository named homebrew-farloop, under Casks/). Then: brew install --cask farloop
cask "farloop" do
  version "0.1.0"
  sha256 "replace with the checksum of the disk image"

  url "https://github.com/farloop/farloop/releases/download/v#{version}/Farloop-#{version}.dmg"
  name "Farloop"
  desc "Finish CLI browser logins from your phone"
  homepage "https://github.com/farloop/farloop"

  depends_on macos: ">= :ventura"

  app "Farloop.app"
  # The command line tool is inside the app.
  binary "#{appdir}/Farloop.app/Contents/Helpers/farloop"

  zap trash: [
    "~/Library/Application Support/Farloop",
    "~/Library/Preferences/dev.farloop.mac.plist",
  ]
end
