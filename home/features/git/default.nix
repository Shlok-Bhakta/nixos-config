{ unstable, ... }:
let
  # GitHub uses the GitHub CLI login (`gh auth login`), which also works over
  # SSH with no browser. The leading "" clears the global helper for these
  # hosts, so git-credential-oauth never waits for a browser on GitHub.
  ghHelper = [
    ""
    "${unstable.gh}/bin/gh auth git-credential"
  ];
in
{
  programs.git = {
    enable = true;
    lfs.enable = true;
    settings = {
      user = {
        name = "Shlok Bhakta";
        email = "shlokbhakta1@gmail.com";
      };
      credential."https://github.com".helper = ghHelper;
      credential."https://gist.github.com".helper = ghHelper;
    };
  };

  # Every other HTTPS host still signs in through the browser.
  programs.git-credential-oauth = {
    enable = true;
  };
}
