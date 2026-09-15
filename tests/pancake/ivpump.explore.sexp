# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func next_key ((issued : 1))
   (seq
      (seq
         (annot "location" "(4:4 4:31)")
         (annot "@" " requires 0 <= issued "))
      (seq
         (annot "location" "(5:4 5:45)")
         (annot "@" " ensures retval == 1 || retval == 2 "))
      (seq
         (annot "location" "(6:8 14:12)")
         (dec (1 local k := (Const 0x2))
            (seq
               (seq
                  (annot "location" "(7:7 UNKNOWN)")
                  (if (Equal (Var local issued) (Const 0x0))
                     (seq
                        (annot "location" "(8:8 8:12)")
                        (local k := (Const 0x1)))
                     (seq
                        (annot "location" "(10:11 UNKNOWN)")
                        (if (Equal (Var local issued) (Const 0x2))
                           (seq
                              (annot "location" "(11:12 11:16)")
                              (local k := (Const 0x1)))
                           (seq
                              (annot "location" "(UNKNOWN UNKNOWN)")
                              skip)))))
               (seq
                  (annot "location" "(14:11 14:12)")
                  (return (Var local k))))))))

(1 func write_command ((k : 1))
   (seq
      (seq
         (annot "location" "(17:4 17:36)")
         (annot "@" " requires k == 1 || k == 2 "))
      (seq
         (annot "location" "(18:8 18:18)")
         (shared_mem_store word (Const 0x2002000) (Var local k)))
      (seq
         (annot "location" "(19:11 19:12)")
         (return (Const 0x0)))))

(1 func read_command ()
   (seq
      (seq
         (annot "location" "(22:4 22:45)")
         (annot "@" " ensures retval == 1 || retval == 2 "))
      (seq
         (annot "location" "(23:8 25:12)")
         (dec (1 local c := (Const 0x0))
            (seq
               (seq
                  (annot "location" "(24:8 24:18)")
                  (shared_mem_load word local c (Const 0x2002000)))
               (seq
                  (annot "location" "(25:11 25:12)")
                  (return (Var local c))))))))

(1 func act ((c : 1))
   (seq
      (seq
         (annot "location" "(28:4 28:36)")
         (annot "@" " requires c == 1 || c == 2 "))
      (seq
         (annot "location" "(29:4 29:15)")
         (ext_call act (Const 0x0) (Const 0x0) (Const 0x0) (Var local c)))
      (seq
         (annot "location" "(30:11 30:12)")
         (return (Const 0x0)))))

