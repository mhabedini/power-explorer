# The small local server for making the film: perl serve.pl port folder-of-lapcheck folder-for-the-results
use strict; use IO::Socket::INET; use File::Basename; use File::Path 'make_path';
my ($port,$root,$save)=@ARGV; $SIG{CHLD}='IGNORE'; $SIG{PIPE}='IGNORE';
my %t=(html=>'text/html; charset=utf-8',css=>'text/css; charset=utf-8',js=>'text/javascript; charset=utf-8',svg=>'image/svg+xml',png=>'image/png',jpg=>'image/jpeg',webp=>'image/webp',avif=>'image/avif',woff2=>'font/woff2',ttf=>'font/ttf',ico=>'image/x-icon',json=>'application/json',webmanifest=>'application/manifest+json');
my $s=IO::Socket::INET->new(LocalAddr=>'127.0.0.1',LocalPort=>$port,Listen=>50,ReuseAddr=>1) or die "port: $!"; print "http://127.0.0.1:$port\n"; $|=1;
while(1){ my $c=$s->accept or next; my $pid=fork; if($pid){close $c;next} binmode $c; 
 my $line=<$c>; exit unless $line; my($m,$u)=split ' ',$line; my $len=0; my($ra,$rb); while(my $h=<$c>){last if $h=~/^\r?\n$/; $len=$1 if $h=~/^content-length:\s*(\d+)/i; ($ra,$rb)=($1,$2) if $h=~/^range:\s*bytes=(\d+)-(\d*)/i}
 $u=~s/\?.*//; $u=~s/%([0-9a-f]{2})/chr hex $1/gie;
 if($m eq 'POST' && $save && $u=~m{^/save/([^/\\]+(?:/[^/\\]+)?)$} && $1!~/\.\./){ my $f="$save/$1"; make_path(dirname $f); open my $o,'>:raw',$f or die; my $b; while($len>0){my $n=read($c,$b,$len>65536?65536:$len); last unless $n; print $o $b; $len-=$n} close $o; print $c "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n"; exit }
 $u.='index.html' if $u=~m{/$}; my $f=$u=~m{^/save/(.+)$} ? "$save/$1" : "$root$u";

 if($u=~/\.\./ || !-f $f){ print $c "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\nNot here: $u"; exit }
 my($e)=$f=~/\.(\w+)$/; open my $i,'<:raw',$f; my $z=-s $f; if(defined $ra && $ra<$z){ $rb=$z-1 if !defined $rb||$rb eq ""||$rb>=$z; my $n=$rb-$ra+1; print $c "HTTP/1.1 206 Partial Content\r\nContent-Type: ".($t{lc $e}||"application/octet-stream")."\r\nContent-Range: bytes $ra-$rb/$z\r\nContent-Length: $n\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"; seek $i,$ra,0; my $b; while($n>0){ my $g=read($i,$b,$n>65536?65536:$n) or last; print $c $b or last; $n-=$g } exit } print $c "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Type: ".($t{lc $e}||'application/octet-stream')."\r\nContent-Length: $z\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"; if($m ne 'HEAD'){my $b; print $c $b while read $i,$b,65536} exit }
