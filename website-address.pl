# Writes everything in website/ that needs the address of the site: canonical links, preview pictures,
# structured data, sitemap.xml, robots.txt and 404.html. Run it again after a page was added or changed:
#   perl website-address.pl https://www.example.org/
# Without an address the pages stay valid, but there is no sitemap.
use strict; use warnings; use utf8; use File::Basename; use JSON::PP;
chdir dirname(__FILE__) . '/website' or die 'no website folder';
my $at = shift // ''; $at .= '/' if $at && $at !~ m{/$};
die "The address starts with https:// and has no page in it.\n" if $at && $at !~ m{^https://[\w.-]+/(?:[\w-]+/)*$};
my $json = JSON::PP->new->canonical->pretty->indent_length(1);
sub slurp { local $/; open my $h, '<:encoding(UTF-8)', $_[0] or die "$_[0]: $!"; <$h> }
# Only what changed is written, as the sitemap names the day of the last change.
sub spit { return if -f $_[0] && slurp($_[0]) eq $_[1]; open my $h, '>:encoding(UTF-8)', $_[0] or die "$_[0]: $!"; print $h $_[1]; close $h }
sub plain { my $t = shift; $t =~ s/<[^>]+>//g; $t =~ s/&amp;/&/g; $t }

my @pages = ('', map { s{/index\.html$}{/}r } sort glob '*/index.html');
my %names;   # what each page is called in the menu
{ my $home = slurp('index.html'); my ($foot) = $home =~ /<footer>(.*)<\/footer>/s; $names{$1} = $2 while $foot =~ /<li><a href="([\w-]+\/)">([^<]+)</g }
my @map;
for my $page (@pages) {
  my $file = "${page}index.html"; my $up = $page ? '../' : ''; my $t = slurp($file);
  my ($title) = $t =~ /<title>(.*?)<\/title>/ or die "$file has no title"; my ($about) = $t =~ /<meta name="description" content="([^"]*)"/ or die "$file has no description";
  my $url = $at . $page; my $picture = 'img/preview-' . ($page =~ s{/}{}r || 'home') . '.jpg'; -f $picture or warn "missing: $picture\n";
  my $shown = $at ? $at . $picture : $up . $picture;

  my %app = ('@type' => 'SoftwareApplication', name => 'Power Explorer', license => 'https://www.gnu.org/licenses/gpl-3.0.html', operatingSystem => 'Windows 10, Windows 11', applicationCategory => 'UtilitiesApplication', author => { '@type' => 'Person', name => 'Mohammad Hosein Abedini' });
  my @graph;
  if (!$page) {
    push @graph, { '@type' => 'WebSite', name => 'Power Explorer', inLanguage => 'en', $at ? ('@id' => "$at#website", url => $at) : () };
    push @graph, { %app, description => plain($about), featureList => [map { $names{$_} } grep { $names{$_} && !/^(?:privacy|install|contact)\// } @pages], $at ? ('@id' => "$at#app", url => $at, image => $shown, downloadUrl => "https://github.com/mhabedini/power-explorer/releases/latest/download/PowerExplorerSetup.exe") : () };
    # The film has a section on the home page. Search engines want its picture and file by full address.
    push @graph, { '@type' => 'VideoObject', '@id' => "$at#film", name => 'Power Explorer: a file explorer for Windows with apps in its tabs', description => 'All the apps of Power Explorer for Windows in about a minute, with music.', duration => 'PT1M6S', uploadDate => '2026-12-30', thumbnailUrl => "${at}img/film.webp", contentUrl => "${at}film/power-explorer.mp4" } if $at;
  } else {
    push @graph, { '@type' => ($page eq 'contact/' ? 'ContactPage' : 'WebPage'), name => plain($title), description => plain($about), inLanguage => 'en', $at ? ('@id' => $url, url => $url, primaryImageOfPage => { '@type' => 'ImageObject', url => $shown }, isPartOf => { '@id' => "$at#website" }, about => { '@id' => "$at#app" }) : (about => \%app) };
    push @graph, { '@type' => 'BreadcrumbList', itemListElement => [ { '@type' => 'ListItem', position => 1, name => 'Power Explorer', item => $at }, { '@type' => 'ListItem', position => 2, name => $names{$page} // die("$page is not in the footer"), item => $url } ] } if $at;
  }
  my $data = $json->encode({ '@context' => 'https://schema.org', '@graph' => \@graph }); $data =~ s/<\//<\\\//g;

  $t =~ s/(<meta property="og:title" content=")[^"]*/$1$title/ or die "$file: og:title"; $t =~ s/(<meta property="og:description" content=")[^"]*/$1$about/ or die "$file: og:description";
  $t =~ s/<link rel="canonical"[^>]*>\n//g; $t =~ s/<meta (?:property="og:(?:url|image)[^"]*"|name="twitter:card")[^>]*>\n//g; $t =~ s/<script type="application\/ld\+json">.*?<\/script>\n//gs;
  $t =~ s{(<meta name="robots"[^>]*>\n)}{$1 . '<link rel="canonical" href="' . ($at ? $url : './') . qq{">\n}}e or die "$file: robots";
  $t =~ s{(<meta property="og:description"[^>]*>\n)}{$1 . ($at ? qq{<meta property="og:url" content="$url">\n} : '') . qq{<meta property="og:image" content="$shown">\n<meta property="og:image:width" content="1200">\n<meta property="og:image:height" content="630">\n<meta name="twitter:card" content="summary_large_image">\n}}e or die "$file: og";
  $t =~ s{</head>}{<script type="application/ld+json">\n$data</script>\n</head>} or die "$file: head";
  spit($file, $t);
  my @d = localtime((stat $file)[9]); push @map, sprintf("  <url><loc>%s</loc><lastmod>%04d-%02d-%02d</lastmod></url>\n", $url, $d[5] + 1900, $d[4] + 1, $d[3]);
}
if ($at) { spit('sitemap.xml', qq{<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n} . join('', @map) . "</urlset>\n") } else { unlink 'sitemap.xml' }
spit('robots.txt', "User-agent: *\nAllow: /\n" . ($at ? "\nSitemap: ${at}sitemap.xml\n" : ''));
if (-f '404.html') { my $t = slurp('404.html'); my $base = $at ? $at =~ s{^https://[^/]+}{}r : '/'; $t =~ s/<base href="[^"]*">/<base href="$base">/ or die '404: base'; spit('404.html', $t) }
print scalar(@pages), " pages", $at ? " for $at" : ', without an address', "\n";
