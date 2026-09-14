# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func say_ping ()
   (seq
      (seq
         (annot "location" "(3:4 3:15)")
         (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x1)))
      (seq
         (annot "location" "(4:11 4:12)")
         (return (Const 0x0)))))

(1 func say_pong ()
   (seq
      (seq
         (annot "location" "(7:4 7:15)")
         (ext_call dbg (Const 0x0) (Const 0x0) (Const 0x0) (Const 0x2)))
      (seq
         (annot "location" "(8:11 8:12)")
         (return (Const 0x0)))))

(1 func tally ((r : 1))
   (seq
      (seq
         (annot "location" "(11:4 11:35)")
         (annot "@" " requires 0 <= r && r < 5 "))
      (seq
         (annot "location" "(12:4 12:34)")
         (annot "@" " ensures retval == r + 1 "))
      (seq
         (annot "location" "(13:11 13:15)")
         (return (Add (Var local r) (Const 0x1))))))

(1 func keep_playing ((r : 1))
   (seq
      (seq
         (annot "location" "(16:4 16:26)")
         (annot "@" " requires 0 <= r "))
      (seq
         (annot "location" "(17:4 17:44)")
         (annot "@" " ensures retval == (r < 5 ? 1 : 0) "))
      (seq
         (annot "location" "(18:11 18:15)")
         (return (Less (Var local r) (Const 0x5))))))

