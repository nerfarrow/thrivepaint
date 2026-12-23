# HDR test pictures

The chart of `rig/mkhdr.py` (8 by 4 patches of 40 pixels: brightness from 0 to 10,000 nits, colours at
203 and 1,000 nits, Rec. 2020's own red, green and blue), made into files by other programs (Debian 13):

    python3 rig/mkhdr.py pq.png pq;  python3 rig/mkhdr.py hlg.png hlg
    avifenc -d 10 -y 444 -q 100 --cicp 9/16/9 -r full pq.png pq.avif
    avifenc -d 10 -y 444 -q 100 --cicp 9/16/9 -r full --clli 1000,400 pq.png pq-clli.avif
    heif-enc -b 10 -q 95 -p chroma=444 --matrix_coefficients 9 --colour_primaries 9 --transfer_characteristic 18 --full_range_flag 1 -o hlg.heic hlg.png
    cjxl pq.png pq.jxl -d 0.3

What `color::tests::hdr_as_paint_net` expects of them is what Paint.NET 5.2.1 made of the same files.
